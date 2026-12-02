//! One running copy at a time. The running copy owns a named mutex and a
//! hidden window of class CLASS; another copy asks it to quit by posting the
//! registered EXIT message (allowed through UIPI, so a normal process can stop
//! an elevated copy) and waits for the mutex. A copy that does not quit in
//! time is ended, so its late exit cannot turn the Windows hotkey back on
//! under the new copy.

use crate::wide::{from_w, w};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, PostMessageW,
    RegisterWindowMessageW, WM_COMMAND,
};

pub const CLASS: &str = "AltShiftFix.Main";
const MUTEX: &str = r"Local\AltShiftFix.Instance";

/// Whether this process runs in the interactive window station (WinSta0),
/// where the user's desktop and the running copy are. A command started over
/// SSH or from a service runs elsewhere: it sees neither the copy's window
/// nor its mutex, and would act as if nothing were running.
pub fn on_user_desktop() -> bool {
    let mut name = [0u16; 64];
    let mut len = 0u32;
    let ok = unsafe {
        GetUserObjectInformationW(
            GetProcessWindowStation(),
            UOI_NAME,
            name.as_mut_ptr().cast(),
            (name.len() * 2) as u32,
            &mut len,
        )
    };
    ok != 0 && from_w(&name).eq_ignore_ascii_case("WinSta0")
}

pub fn exit_message() -> u32 {
    unsafe { RegisterWindowMessageW(w("AltShiftFix.Exit").as_ptr()) }
}

pub struct Window {
    pub hwnd: HWND,
    pub pid: u32,
    pub class: String,
    pub title: String,
}

pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn cb(hwnd: HWND, out: LPARAM) -> i32 {
        let out = unsafe { &mut *(out as *mut Vec<Window>) };
        let mut class = [0u16; 128];
        let mut title = [0u16; 1024];
        let mut pid = 0u32;
        unsafe {
            GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        out.push(Window {
            hwnd,
            pid,
            class: from_w(&class),
            title: from_w(&title),
        });
        1
    }
    let mut out: Vec<Window> = Vec::new();
    unsafe { EnumWindows(Some(cb), &mut out as *mut _ as LPARAM) };
    out
}

/// Running copies other than this process.
pub fn others() -> Vec<Window> {
    let me = unsafe { GetCurrentProcessId() };
    windows()
        .into_iter()
        .filter(|x| x.class == CLASS && x.pid != me)
        .collect()
}

/// Copies of the AutoHotkey version (v1.x): hidden AutoHotkey windows titled
/// "<path>\alt-shift-fix.ahk - AutoHotkey v<version>".
pub fn legacy_copies() -> Vec<Window> {
    windows()
        .into_iter()
        .filter(|x| {
            x.class == "AutoHotkey"
                && x.title.split(" - AutoHotkey v").next().is_some_and(|p| {
                    p.len() < x.title.len() && p.to_lowercase().ends_with(r"\alt-shift-fix.ahk")
                })
        })
        .collect()
}

pub struct Guard(HANDLE);
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn try_acquire() -> Option<Guard> {
    unsafe {
        let h = CreateMutexW(null_mut(), 1, w(MUTEX).as_ptr());
        let existed = GetLastError() == ERROR_ALREADY_EXISTS;
        if h.is_null() {
            return None; // exists and not ours to open (elevated copy)
        }
        if existed {
            CloseHandle(h);
            return None;
        }
        Some(Guard(h))
    }
}

fn wait_acquire(timeout: Duration) -> Option<Guard> {
    let start = Instant::now();
    loop {
        if let Some(g) = try_acquire() {
            return Some(g);
        }
        if start.elapsed() >= timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn terminate(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        ok
    }
}

/// Ask every other copy (and the AutoHotkey version) to quit.
pub fn ask_others_to_exit() -> usize {
    let msg = exit_message();
    let mut n = 0;
    for x in others() {
        unsafe { PostMessageW(x.hwnd, msg, 0, 0) };
        n += 1;
    }
    for x in legacy_copies() {
        unsafe { PostMessageW(x.hwnd, WM_COMMAND, 65405, 0) }; // AutoHotkey ID_FILE_EXIT
        n += 1;
    }
    n
}

fn wait_gone(timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if others().is_empty() && legacy_copies().is_empty() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    others().is_empty() && legacy_copies().is_empty()
}

/// Become the only running copy: stop the others, end them after 5 s.
pub fn become_single() -> Option<Guard> {
    if let Some(g) = try_acquire() {
        if legacy_copies().is_empty() {
            return Some(g);
        }
        ask_others_to_exit();
        if !wait_gone(Duration::from_secs(5)) {
            end_stragglers();
        }
        return Some(g);
    }
    ask_others_to_exit();
    if let Some(g) = wait_acquire(Duration::from_secs(5)) {
        return Some(g);
    }
    end_stragglers();
    wait_acquire(Duration::from_secs(2))
}

fn end_stragglers() {
    for x in others() {
        let ok = terminate(x.pid);
        crate::log::error(format!("copy {} did not quit in 5 s; ended: {ok}", x.pid));
    }
    // The AutoHotkey version runs with UI Access, and Windows does not let a
    // normal process post to it, so it usually ends up here. Expected.
    for x in legacy_copies() {
        let ok = terminate(x.pid);
        crate::log::debug(format!("AutoHotkey version {} ended: {ok}", x.pid));
    }
}

/// `stop`: ask the running copy to quit and wait until it has ended.
pub fn stop_running() -> Result<usize, String> {
    let mut stopped = 0;
    // A copy can start while this waits (the task fires every 5 minutes
    // and at unlock): stop that one too, a few times at most.
    for _ in 0..3 {
        let n = ask_others_to_exit();
        stopped += n;
        if n > 0 && !wait_gone(Duration::from_secs(5)) {
            end_stragglers();
            if !wait_gone(Duration::from_secs(2)) {
                return Err(if others().is_empty() {
                    // 1.x with UI Access runs above a normal process.
                    "the AutoHotkey version (1.x) is running and cannot be ended from here: \
                     exit it from its tray icon, or install without --user"
                        .into()
                } else {
                    "the running copy did not quit and could not be ended (it may run elevated)"
                        .into()
                });
            }
        }
        // Its window goes first; it restores the hotkeys after that and
        // releases the mutex when the process ends. Callers write the hotkeys
        // or replace the exe next, so wait for the end.
        if wait_acquire(Duration::from_secs(5)).is_some() {
            return Ok(stopped);
        }
    }
    Err("a copy is still running: it keeps starting again or does not exit".into())
}
