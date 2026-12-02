//! Switching: ask the focused window to move to a layout with
//! WM_INPUTLANGCHANGEREQUEST. Going through Win+Space instead hits the same
//! unreliable Windows switcher this program replaces. The request names the
//! layout itself, not "next", so sending it again cannot switch twice.

use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};

pub struct Target {
    /// The focused control, or the foreground window when it has none.
    pub hwnd: HWND,
    /// The foreground (top-level) window.
    pub top: HWND,
    /// Thread of `hwnd`; its keyboard layout is the one to change.
    pub thread: u32,
}

fn thread_of(hwnd: HWND) -> u32 {
    unsafe { GetWindowThreadProcessId(hwnd, null_mut()) }
}

pub fn layout_of_thread(thread: u32) -> HKL {
    unsafe { GetKeyboardLayout(thread) }
}

pub fn focus_target() -> Option<Target> {
    let top = unsafe { GetForegroundWindow() };
    if top.is_null() {
        return None;
    }
    // Dialogs ignore the request on the top-level window: send it to the
    // focused control when there is one.
    let mut gui: GUITHREADINFO = unsafe { std::mem::zeroed() };
    gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    let ok = unsafe { GetGUIThreadInfo(thread_of(top), &mut gui) } != 0;
    let hwnd = if ok && !gui.hwndFocus.is_null() {
        gui.hwndFocus
    } else {
        top
    };
    Some(Target {
        hwnd,
        top,
        thread: thread_of(hwnd),
    })
}

/// Installed layouts, in the order Windows returns them.
pub fn layouts() -> Vec<HKL> {
    let n = unsafe { GetKeyboardLayoutList(0, null_mut()) };
    if n <= 0 {
        return Vec::new();
    }
    let mut list: Vec<HKL> = vec![null_mut(); n as usize];
    let n = unsafe { GetKeyboardLayoutList(n, list.as_mut_ptr()) };
    list.truncate(n.max(0) as usize);
    list
}

/// The layout after `cur` in `list`, wrapping around; the first one when
/// `cur` is not in the list.
pub fn next_in(list: &[HKL], cur: HKL) -> Option<HKL> {
    if list.len() < 2 {
        return None;
    }
    let i = list.iter().position(|&h| h == cur);
    Some(i.map_or(list[0], |i| list[(i + 1) % list.len()]))
}

pub fn request(hwnd: HWND, layout: HKL) {
    unsafe { PostMessageW(hwnd, WM_INPUTLANGCHANGEREQUEST, 0, layout as isize) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(v: usize) -> HKL {
        v as HKL
    }

    #[test]
    fn cycles_and_wraps() {
        let list = [h(1), h(2), h(3)];
        assert_eq!(next_in(&list, h(1)), Some(h(2)));
        assert_eq!(next_in(&list, h(3)), Some(h(1)));
        assert_eq!(next_in(&list, h(9)), Some(h(1)));
        assert_eq!(next_in(&[h(1)], h(1)), None);
    }
}
