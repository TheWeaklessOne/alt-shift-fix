//! The running program: a hidden window, a low-level keyboard hook and a few
//! timers, all on one thread. The hook callback only updates the chord state
//! (and sends the mask key when needed); switching runs from the message loop
//! right after the callback returns, so the hook always answers quickly.

use crate::chord::{Action, Chord, VK_MASK};
use crate::wide::w;
use crate::{hotkeys, instance, layout, log};
use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, SetPriorityClass,
    SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, KillTimer, MSG, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetTimer, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_KEYDOWN,
    WM_KEYUP, WM_QUERYENDSESSION, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Marks the program's own injected keys (dwExtraInfo), so its hook skips them.
const MAGIC: usize = 0x4153_4658; // "ASFX"
const WM_APP_SWITCH: u32 = WM_APP + 1;
const TIMER_RESYNC: usize = 1; // lost key-ups, every second
const TIMER_REHOOK: usize = 2; // reinstall the hook, every 5 minutes
const TIMER_SETTINGS: usize = 3; // Windows hotkey still off, every 30 s
const TIMER_RESULT: usize = 4; // --debug: layout 300 ms after a switch

struct State {
    hwnd: HWND,
    hook: HHOOK,
    chord: Chord,
    exit_msg: u32,
    /// --debug: the last switch request, checked by TIMER_RESULT.
    pending: Option<layout::Request>,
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
    let action = with(|s| {
        let a = s.chord.key(vk, down, now());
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
    match action {
        Some((Action::Mask, _)) => send_mask(),
        Some((Action::Switch, hwnd)) => unsafe {
            PostMessageW(hwnd, WM_APP_SWITCH, 0, 0);
        },
        _ => {}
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
/// load). Install a fresh one now and then; the new one goes in before the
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
    let Some(req) = layout::switch_next() else {
        return;
    };
    if log::debug_enabled() {
        log::debug(format!(
            "switch {:04X} -> {:04X} (thread {})",
            req.from as usize & 0xFFFF,
            req.to as usize & 0xFFFF,
            req.thread
        ));
        // Check 300 ms later; a newer switch replaces the pending check.
        with(|s| s.pending = Some(req));
        unsafe { SetTimer(hwnd, TIMER_RESULT, 300, None) };
    }
}

fn on_timer(hwnd: HWND, id: usize) {
    match id {
        TIMER_RESYNC => {
            with(|s| {
                s.chord
                    .resync(now(), |vk| unsafe { GetAsyncKeyState(vk as i32) } < 0)
            });
        }
        TIMER_REHOOK => rehook(),
        TIMER_SETTINGS => {
            if hotkeys::disable() {
                log::debug("Windows hotkey was back on; turned it off again");
            }
        }
        TIMER_RESULT => {
            unsafe { KillTimer(hwnd, TIMER_RESULT) };
            if let Some(Some(req)) = with(|s| s.pending.take()) {
                let got = layout::layout_of_thread(req.thread);
                log::debug(format!(
                    "result {:04X} (wanted {:04X})",
                    got as usize & 0xFFFF,
                    req.to as usize & 0xFFFF
                ));
            }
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
            WM_QUERYENDSESSION => return Some(1),
            WM_ENDSESSION => {
                if wparam != 0 {
                    // Signing out or shutting down: the process may be ended
                    // right after this returns, so give Alt+Shift back now.
                    hotkeys::restore();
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

/// Runs until asked to quit. Returns the process exit code.
pub fn run() -> i32 {
    let Some(_guard) = instance::become_single() else {
        log::error("another copy is running and could not be stopped");
        return 1;
    };
    unsafe {
        SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    hotkeys::record_once();
    hotkeys::disable();

    let hwnd = create_window();
    if hwnd.is_null() {
        log::error(format!(
            "CreateWindowEx failed: {}",
            std::io::Error::last_os_error()
        ));
        hotkeys::restore();
        return 1;
    }
    let exit_msg = instance::exit_message();
    unsafe { ChangeWindowMessageFilterEx(hwnd, exit_msg, MSGFLT_ALLOW, null_mut()) };
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            hwnd,
            hook: null_mut(),
            chord: Chord::new(),
            exit_msg,
            pending: None,
        })
    });
    rehook();
    unsafe {
        SetTimer(hwnd, TIMER_RESYNC, 1000, None);
        SetTimer(hwnd, TIMER_REHOOK, 5 * 60 * 1000, None);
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
    hotkeys::restore();
    log::debug("exited, hotkeys restored");
    0
}
