//! The running program: a hidden window, a low-level keyboard hook and a few
//! timers, all on one thread. The hook callback only updates the chord state
//! (and sends the mask key when needed); switching runs from the message loop
//! right after the callback returns, so the hook always answers quickly.

use crate::chord::{Chord, VK_LMENU, VK_LSHIFT, VK_MASK, VK_RMENU, VK_RSHIFT, is_fake_shift};
use crate::wide::w;
use crate::{hotkeys, instance, layout, log};
use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
    WTS_SESSIONSTATE_UNLOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSRegisterSessionNotification, WTSSessionInfoEx, WTSUnRegisterSessionNotification,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, SetPriorityClass,
    SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, KillTimer, MSG, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetTimer, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_KEYDOWN,
    WM_KEYUP, WM_QUERYENDSESSION, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Marks the program's own injected keys (dwExtraInfo), so its hook skips them.
const MAGIC: usize = 0x4153_4658; // "ASFX"
const WM_APP_SWITCH: u32 = WM_APP + 1;
const TIMER_RESYNC: usize = 1; // lost key-ups and a dead hook, every second
const TIMER_REHOOK: usize = 2; // reinstall the hook, every 30 s
const TIMER_SETTINGS: usize = 3; // lock state and Windows hotkey, every 30 s
const TIMER_VERIFY: usize = 4; // did the last switch take effect, 80 ms after it
const VERIFY_MS: u32 = 80;
/// Retries when the window has not taken the layout yet. The request names
/// the layout, so a retry cannot switch twice.
const RETRIES: u8 = 2;
/// A second chord this soon after the first continues from the layout the
/// first one asked for, even if the app has not applied it yet.
const CHAIN_MS: u64 = 300;
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

/// The last switch request, kept to check it and to chain fast chords.
#[derive(Clone, Copy)]
struct Sent {
    thread: u32,
    focus: HWND,
    top: HWND,
    from: HKL,
    to: HKL,
    at: u64,
    retries: u8,
}

struct State {
    hwnd: HWND,
    hook: HHOOK,
    chord: Chord,
    exit_msg: u32,
    last: Option<Sent>,
    /// Workstation locked: the Windows hotkey is given back meanwhile.
    locked: bool,
    /// Signing out or shutting down: leave the restored hotkey alone.
    ending: bool,
    /// Resync ticks in a row on which Windows reported Alt or Shift down
    /// while the hook never saw the key go down.
    hook_misses: u8,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn now() -> u64 {
    unsafe { GetTickCount64() }
}

fn hex(h: HKL) -> String {
    format!("{:04X}", h as usize & 0xFFFF)
}

fn send_mask() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_MASK,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MAGIC,
            },
        },
    };
    let inputs = [key(0), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let msg = wparam as u32;
        let _ = std::panic::catch_unwind(|| on_key(msg, kb));
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

fn on_key(msg: u32, kb: &KBDLLHOOKSTRUCT) {
    if kb.dwExtraInfo == MAGIC {
        return;
    }
    let down = match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return,
    };
    let vk = kb.vkCode as u16;
    // Fake Shift events around numpad keys (see chord::is_fake_shift): the
    // user still holds Shift. The fake Shift-down after the numpad key only
    // confirms that, so count the key as held (resync may have dropped it
    // while Windows reported it up), without arming anything.
    if is_fake_shift(vk, kb.scanCode) {
        log::debug(format!(
            "fake shift vk={vk:02X} sc={:X} ignored",
            kb.scanCode
        ));
        if down {
            with(|s| s.chord.seed(vk, now()));
        }
        return;
    }
    let action = with(|s| {
        let a = s.chord.key(
            vk,
            down,
            now(),
            |k| unsafe { GetAsyncKeyState(k as i32) } < 0,
        );
        if log::debug_enabled() {
            log::debug(format!(
                "{} vk={:02X} sc={:X} flags={:X} -> {:?} armed={}",
                if down { "down" } else { "up  " },
                vk,
                kb.scanCode,
                kb.flags,
                a,
                s.chord.armed()
            ));
        }
        (a, s.hwnd)
    });
    if let Some((a, hwnd)) = action {
        if a.mask {
            send_mask();
        }
        if a.switch {
            unsafe { PostMessageW(hwnd, WM_APP_SWITCH, 0, 0) };
        }
    }
}

fn install_hook() -> HHOOK {
    let h = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(hook_proc),
            GetModuleHandleW(null_mut()),
            0,
        )
    };
    if h.is_null() {
        log::error(format!(
            "SetWindowsHookEx failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    h
}

/// Windows silently removes a low-level hook that answers too slowly (heavy
/// load). Install a fresh one every 30 s; the new one goes in before the
/// old one is removed, so no event is missed, and the chord state ignores the
/// duplicates the two hooks see in between.
fn rehook() {
    let fresh = install_hook();
    if fresh.is_null() {
        return;
    }
    if let Some(old) = with(|s| std::mem::replace(&mut s.hook, fresh))
        && !old.is_null()
    {
        unsafe { UnhookWindowsHookEx(old) };
    }
}

fn do_switch(hwnd: HWND) {
    let Some(t) = layout::focus_target() else {
        return;
    };
    let list = layout::layouts();
    let t_now = now();
    let mut cur = layout::layout_of_thread(t.thread);
    if let Some(Some(prev)) = with(|s| s.last)
        && prev.thread == t.thread
        && t_now.saturating_sub(prev.at) < CHAIN_MS
    {
        cur = prev.to;
    }
    let Some(next) = layout::next_in(&list, cur) else {
        return;
    };
    layout::request(t.hwnd, next);
    log::debug(format!(
        "switch {} -> {} (thread {})",
        hex(cur),
        hex(next),
        t.thread
    ));
    with(|s| {
        s.last = Some(Sent {
            thread: t.thread,
            focus: t.hwnd,
            top: t.top,
            from: cur,
            to: next,
            at: t_now,
            retries: 0,
        })
    });
    unsafe { SetTimer(hwnd, TIMER_VERIFY, VERIFY_MS, None) };
}

/// The window has not taken the layout yet: ask again, first through the
/// top-level window (some apps only handle it there), then the focused
/// control again. A newer switch replaces `last` and restarts this.
fn verify(hwnd: HWND) {
    unsafe { KillTimer(hwnd, TIMER_VERIFY) };
    let Some(Some(sent)) = with(|s| s.last) else {
        return;
    };
    let got = layout::layout_of_thread(sent.thread);
    if got == sent.to {
        log::debug(format!("result {} ok", hex(got)));
        return;
    }
    if sent.retries >= RETRIES {
        log::debug(format!(
            "result {} (wanted {}, from {}): not applied after {} retries",
            hex(got),
            hex(sent.to),
            hex(sent.from),
            RETRIES
        ));
        return;
    }
    let target = if sent.retries == 0 {
        sent.top
    } else {
        sent.focus
    };
    layout::request(target, sent.to);
    log::debug(format!(
        "result {} (wanted {}): retry {}",
        hex(got),
        hex(sent.to),
        sent.retries + 1
    ));
    with(|s| {
        if let Some(l) = s.last.as_mut() {
            l.retries += 1;
        }
    });
    unsafe { SetTimer(hwnd, TIMER_VERIFY, VERIFY_MS, None) };
}

fn resync() {
    let dead = with(|s| {
        s.chord
            .resync(now(), |vk| unsafe { GetAsyncKeyState(vk as i32) } < 0);
        // A hook Windows has dropped sees nothing: Windows then reports Alt
        // or Shift down while the chord state never saw it go down.
        let unseen = [VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT]
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } < 0 && !s.chord.is_down(vk));
        s.hook_misses = if unseen { s.hook_misses + 1 } else { 0 };
        s.hook_misses >= 2
    });
    if dead == Some(true) {
        // A debug line, not an error: a key pressed where the hook cannot see
        // it (an elevated window in front of a user-mode copy) looks the
        // same, and the 30 s reinstall covers a hook Windows really dropped.
        log::debug("the keyboard hook missed a held Alt or Shift twice; reinstalled it");
        rehook();
        with(|s| s.hook_misses = 0);
        seed_held_keys();
    }
}

/// A key held since before the hook was installed is never seen going down:
/// count it as held, so the dead-hook check does not fire until it is
/// released.
fn seed_held_keys() {
    with(|s| {
        for vk in [VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT] {
            if unsafe { GetAsyncKeyState(vk as i32) } < 0 {
                s.chord.seed(vk, now());
            }
        }
    });
}

fn on_timer(hwnd: HWND, id: usize) {
    match id {
        TIMER_RESYNC => resync(),
        TIMER_REHOOK => rehook(),
        TIMER_SETTINGS => {
            let Some((locked, ending)) = with(|s| (s.locked, s.ending)) else {
                return;
            };
            if ending {
                return;
            }
            // Lock and unlock come as session events; this catches one that
            // was missed (before registering, or a failed registration).
            // Only a definite answer counts: "unknown" changes nothing.
            let Some(now_locked) = session_locked() else {
                return;
            };
            if now_locked != locked {
                on_session_change(if now_locked {
                    WTS_SESSION_LOCK
                } else {
                    WTS_SESSION_UNLOCK
                });
            } else if !locked && hotkeys::disable() {
                log::debug("Windows hotkey was back on; turned it off again");
            }
        }
        TIMER_VERIFY => verify(hwnd),
        _ => {}
    }
}

/// The hook does not see the lock screen (a separate desktop), so give the
/// Windows hotkey back while the workstation is locked.
fn on_session_change(event: usize) {
    match event {
        WTS_SESSION_LOCK => {
            with(|s| s.locked = true);
            hotkeys::restore(true);
            log::debug("locked: Windows hotkey restored");
        }
        WTS_SESSION_UNLOCK => {
            with(|s| s.locked = false);
            hotkeys::disable();
            log::debug("unlocked: Windows hotkey off");
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let r = std::panic::catch_unwind(|| {
        let exit_msg = with(|s| s.exit_msg).unwrap_or(0);
        match msg {
            WM_APP_SWITCH => do_switch(hwnd),
            WM_TIMER => on_timer(hwnd, wparam),
            WM_WTSSESSION_CHANGE => on_session_change(wparam),
            WM_QUERYENDSESSION => return Some(1),
            WM_ENDSESSION => {
                if wparam != 0 {
                    // Signing out or shutting down: the process may be ended
                    // right after this returns, so give Alt+Shift back now.
                    with(|s| s.ending = true);
                    hotkeys::restore(true);
                    log::debug("session ending: hotkeys restored");
                }
                return Some(0);
            }
            WM_CLOSE => unsafe {
                DestroyWindow(hwnd);
            },
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            m if m != 0 && m == exit_msg => unsafe {
                DestroyWindow(hwnd);
            },
            _ => return None,
        }
        Some(0)
    });
    match r {
        Ok(Some(v)) => v,
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn create_window() -> HWND {
    let class = w(instance::CLASS);
    unsafe {
        let hinst = GetModuleHandleW(null_mut());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        // A hidden top-level window (not message-only): it has to receive the
        // WM_QUERYENDSESSION/WM_ENDSESSION broadcast. Never shown.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            w("alt-shift-fix").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        )
    }
}

/// Whether this session is locked now (WTSSessionInfoEx): None when Windows
/// does not say (the query fails, or the flags read "unknown").
pub fn session_locked() -> Option<bool> {
    unsafe {
        let mut buf: *mut u16 = null_mut();
        let mut len = 0u32;
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buf,
            &mut len,
        ) == 0
            || buf.is_null()
        {
            return None;
        }
        let info = &*(buf as *const WTSINFOEXW);
        let flags = if info.Level == 1 {
            info.Data.WTSInfoExLevel1.SessionFlags
        } else {
            -1
        };
        WTSFreeMemory(buf.cast());
        match flags {
            f if f == WTS_SESSIONSTATE_LOCK as i32 => Some(true),
            f if f == WTS_SESSIONSTATE_UNLOCK as i32 => Some(false),
            _ => None,
        }
    }
}

/// Runs until asked to quit. Returns the process exit code.
pub fn run() -> i32 {
    // A crash must not open a Windows error dialog either.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let Some(_guard) = instance::become_single() else {
        log::error("another copy is running and could not be stopped");
        return 1;
    };
    unsafe {
        SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    hotkeys::record_once();

    let hwnd = create_window();
    if hwnd.is_null() {
        log::error(format!(
            "CreateWindowEx failed: {}",
            std::io::Error::last_os_error()
        ));
        return 1;
    }
    let exit_msg = instance::exit_message();
    unsafe {
        ChangeWindowMessageFilterEx(hwnd, exit_msg, MSGFLT_ALLOW, null_mut());
        if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
            log::error(format!(
                "WTSRegisterSessionNotification failed: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    // Registered first, so an unlock right after this check is not missed.
    // Started while the PC is locked (the task brings back a copy that
    // died): keep the Windows hotkey for the lock screen until unlock.
    // Unknown counts as unlocked: otherwise a PC that never answers would
    // keep the Windows hotkey on for good.
    let locked = session_locked() == Some(true);
    if locked {
        hotkeys::restore(true);
    } else {
        hotkeys::disable();
    }
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            hwnd,
            hook: null_mut(),
            chord: Chord::new(),
            exit_msg,
            last: None,
            locked,
            ending: false,
            hook_misses: 0,
        })
    });
    rehook();
    seed_held_keys();
    unsafe {
        SetTimer(hwnd, TIMER_RESYNC, 1000, None);
        // Often: a dropped hook that only sees short taps is never caught by
        // the dead-hook check (it needs a key held for two seconds).
        SetTimer(hwnd, TIMER_REHOOK, 30 * 1000, None);
        SetTimer(hwnd, TIMER_SETTINGS, 30 * 1000, None);
    }
    log::debug(format!("started, pid {}", std::process::id()));

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if let Some(hook) = with(|s| s.hook)
        && !hook.is_null()
    {
        unsafe { UnhookWindowsHookEx(hook) };
    }
    unsafe { WTSUnRegisterSessionNotification(hwnd) };
    hotkeys::restore(true);
    log::debug("exited, hotkeys restored");
    0
}
