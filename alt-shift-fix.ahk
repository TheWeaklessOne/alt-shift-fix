#Requires AutoHotkey v2.0
#SingleInstance Off   ; handled below: the built-in prompt would show a window
#NoTrayIcon
#Warn All, Off

; Never show an error dialog: the callbacks run on every key event, so one bug
; would open a window per keystroke. Log the error and drop that event instead.
OnError(LogError)
LogError(e, mode) {
    try FileAppend(Format("{} {}: {} ({} line {})`n", A_Now, Type(e), e.Message, e.What, e.Line)
        , A_ScriptDir "\alt-shift-fix.errors.log")
    return 1
}

; Alt+Shift layout switch that also works when both keys go down together.
; Windows 11 drops a share of those presses, so this script turns the system
; hotkey off (HKCU\Keyboard Layout\Toggle = 3) and copies its behaviour:
; - the chord arms when the second of Alt and Shift goes down;
; - the layout switches as soon as either key is released, so holding Shift
;   and tapping Alt (or the reverse) switches on every tap;
; - a new key-down while armed cancels it (Alt+Shift+Tab); keys held from
;   before the chord, such as W in a game, do not;
; - Ctrl or Win held blocks it, so Ctrl+Alt+Shift shortcuts are left alone.
; Run with /debug to log events to alt-shift-fix.log next to the script.

; The script must run under AutoHotkey64_UIA.exe so it can switch layouts in
; windows run as administrator. A plain AutoHotkey64.exe start (double-click,
; logon task) hands over to the UIA build and quits.
if !InStr(A_AhkPath, "_UIA") {
    args := ""
    for a in A_Args
        args .= ' "' a '"'
    try Run('"' StrReplace(A_AhkPath, ".exe", "_UIA.exe") '" "' A_ScriptFullPath '"' args)
    ExitApp
}

; One copy at a time: ask any other copy of this script to quit (its OnExit
; runs) and wait for it; end it if it does not quit in 5 s, so its OnExit
; cannot turn the Windows hotkey back on after this copy has turned it off.
; #SingleInstance Force would do the same but may show a prompt when it cannot
; close the other copy. A copy is any AutoHotkey main window whose title names
; this script file, whatever the AutoHotkey version or path spelling.
LongPath(path) {
    buf := Buffer(65536)
    n := DllCall("GetLongPathNameW", "Str", path, "Ptr", buf, "UInt", 32768, "UInt")
    return n ? StrGet(buf, n, "UTF-16") : path
}
CloseOtherCopies() {
    DetectHiddenWindows(true)
    self := LongPath(A_ScriptFullPath)
    for hwnd in WinGetList("ahk_class AutoHotkey") {
        if (hwnd = A_ScriptHwnd)
            continue
        title := ""
        try title := WinGetTitle(hwnd)
        if !RegExMatch(title, "^(.*) - AutoHotkey v", &m) || (LongPath(m[1]) != self)  ; != is case-insensitive
            continue
        try PostMessage(0x111, 65405, 0, , hwnd)   ; WM_COMMAND, ID_FILE_EXIT
        closed := false
        try closed := WinWaitClose(hwnd, , 5)
        if !closed
            try ProcessClose(WinGetPID(hwnd))
    }
}
CloseOtherCopies()

; uninstall.ps1 starts the script with /exit to stop the running copy.
if (A_Args.Length && A_Args[1] = "/exit")
    ExitApp

DEBUG := A_Args.Length && A_Args[1] = "/debug"
LOG_FILE := A_ScriptDir "\alt-shift-fix.log"

DisableSystemHotkey()
; Give Alt+Shift back to Windows whenever the script stops (sign-out, shutdown,
; uninstall), so after the next sign-in it works before the script has started.
OnExit(RestoreSystemHotkey)

; vkE8 is unassigned; the script sends it as a mask key and must not see it
; as "another key pressed", which would cancel the chord it was sent for.
VK_MASK := 0xE8
VK_LSHIFT := 0xA0, VK_RSHIFT := 0xA1, VK_LALT := 0xA4, VK_RALT := 0xA5
BLOCKERS := Map(0xA2, "LCtrl", 0xA3, "RCtrl", 0x5B, "LWin", 0x5C, "RWin")

switchSeq := 0       ; /debug only: number of the latest switch
held := Map()        ; vk -> A_TickCount of its key-down, for Alt, Shift and BLOCKERS
armed := false

ih := InputHook("V L0")
ih.KeyOpt("{All}", "N")
ih.OnKeyDown := KeyDown
ih.OnKeyUp := KeyUp
ih.Start()
SetTimer(ResyncKeys, 1000)
SetTimer(RefreshHook, 600000)
DebugLog("started")
; No mouse hook on purpose: with an 8 kHz mouse it would sit on every motion
; event. Like Windows, Shift+Alt+drag therefore switches on release.

DebugLog(msg) {
    if DEBUG
        try FileAppend(A_TickCount " " msg "`n", LOG_FILE)
}

; Windows Settings can put the system hotkey back; with both active every
; press would switch twice. Make sure it stays off.
DisableSystemHotkey() {
    key := "HKCU\Keyboard Layout\Toggle"
    changed := false
    for name in ["Hotkey", "Language Hotkey", "Layout Hotkey"] {
        cur := ""
        try cur := RegRead(key, name)
        if (cur != "3") {
            RegWrite("3", "REG_SZ", key, name)
            changed := true
        }
    }
    if changed
        DllCall("SystemParametersInfo", "UInt", 0x5B, "UInt", 0, "Ptr", 0, "UInt", 2)  ; SPI_SETLANGTOGGLE
}

; Put back the values install.ps1 recorded in original-hotkeys.json, or the
; Windows defaults (values removed) when there is no record.
RestoreSystemHotkey(*) {
    key := "HKCU\Keyboard Layout\Toggle"
    saved := ""
    try saved := FileRead(A_ScriptDir "\original-hotkeys.json")
    for name in ["Hotkey", "Language Hotkey", "Layout Hotkey"] {
        if RegExMatch(saved, '"' name '"\s*:\s*"([^"]*)"', &m) {
            try RegWrite(m[1], "REG_SZ", key, name)
        } else {
            try RegDelete(key, name)
        }
    }
    DllCall("SystemParametersInfo", "UInt", 0x5B, "UInt", 0, "Ptr", 0, "UInt", 2)
}

IsAlt(vk) => vk = VK_LALT || vk = VK_RALT
IsShift(vk) => vk = VK_LSHIFT || vk = VK_RSHIFT
IsTracked(vk) => IsAlt(vk) || IsShift(vk) || BLOCKERS.Has(vk)

AltDown() => held.Has(VK_LALT) || held.Has(VK_RALT)
ShiftDown() => held.Has(VK_LSHIFT) || held.Has(VK_RSHIFT)
BlockerDown() {
    for vk in BLOCKERS
        if held.Has(vk)
            return true
    return false
}

KeyDown(ih, vk, sc) {
    global armed
    Critical
    if (!vk || vk = VK_MASK)
        return
    DebugLog(Format("down vk={:X} sc={:X}", vk, sc))
    if IsTracked(vk)
        held[vk] := A_TickCount
    if !(IsAlt(vk) || IsShift(vk)) {
        armed := false      ; a new key-down cancels the chord, as in Windows
        return
    }
    wasArmed := armed
    armed := AltDown() && ShiftDown() && !BlockerDown()
    ; Shift held, then Alt: the app would see a lone Alt press and open its
    ; menu bar on release. A masking key in between stops that.
    if (armed && !wasArmed && IsAlt(vk))
        SendInput("{Blind}{vkE8}")
}

KeyUp(ih, vk, sc) {
    global armed
    Critical
    if (!vk || vk = VK_MASK)
        return
    DebugLog(Format("up   vk={:X} sc={:X}", vk, sc))
    if held.Has(vk)
        held.Delete(vk)
    if !(IsAlt(vk) || IsShift(vk))
        return
    if armed {
        armed := false
        SwitchLayout()
    }
}

; A key-up can be lost (secure desktop, UAC prompt), which would leave a key
; "held" and block or fake the chord. Once a second, drop keys the system no
; longer reports as down. Keys pressed in the last 500 ms are left alone, so
; events still queued behind the timer are not misread.
ResyncKeys() {
    global armed
    Critical
    stale := []
    for vk, since in held
        if (A_TickCount - since > 500 && !(DllCall("GetAsyncKeyState", "Int", vk, "Short") & 0x8000))
            stale.Push(vk)
    for vk in stale
        held.Delete(vk)
    if !(AltDown() && ShiftDown())
        armed := false
}

; Windows silently removes a low-level hook that ever answers too slowly
; (heavy load, e.g. a game loading). Reinstall it now and then while idle.
RefreshHook() {
    if (held.Count = 0) {
        ih.Stop()
        ih.Start()
    }
}

; Ask the focused window to move to the next layout in the system list.
; Going through Win+Space instead hits the same flaky Windows switcher.
SwitchLayout() {
    hwnd := WinExist("A")
    if !hwnd
        return
    ; Dialogs ignore the request on the top-level window, so prefer the focused control.
    target := hwnd
    try target := ControlGetFocus(hwnd) || hwnd
    tid := DllCall("GetWindowThreadProcessId", "Ptr", target, "Ptr", 0, "UInt")
    cur := DllCall("GetKeyboardLayout", "UInt", tid, "Ptr")
    n := DllCall("GetKeyboardLayoutList", "Int", 0, "Ptr", 0, "Int")
    if (n < 2)
        return
    list := Buffer(n * A_PtrSize)
    DllCall("GetKeyboardLayoutList", "Int", n, "Ptr", list, "Int")
    next := NumGet(list, 0, "Ptr")
    Loop n {
        if (NumGet(list, (A_Index - 1) * A_PtrSize, "Ptr") = cur) {
            next := NumGet(list, Mod(A_Index, n) * A_PtrSize, "Ptr")
            break
        }
    }
    if DEBUG
        try DebugLog(Format("switch {:X} -> {:X} in {}", cur & 0xFFFF, next & 0xFFFF, WinGetProcessName(hwnd)))
    PostMessage(0x50, 0, next, target)  ; WM_INPUTLANGCHANGEREQUEST
    if DEBUG {
        ; Check the layout 300 ms later, unless another switch came first: then
        ; the layout would show that switch, and the next one's "cur" in the
        ; log already says whether this one was applied.
        global switchSeq
        seq := ++switchSeq
        SetTimer(() => seq = switchSeq ? DebugLog(Format("result {:X} (wanted {:X})"
            , DllCall("GetKeyboardLayout", "UInt", tid, "Ptr") & 0xFFFF, next & 0xFFFF)) : 0, -300)
    }
}
