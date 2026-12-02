//! The Windows input-language hotkey settings (HKCU\Keyboard Layout\Toggle).
//! While the program runs, all three values are "3" (not assigned): with the
//! Windows hotkey also active, every press would switch twice. The user's own
//! values are recorded once in HKCU\Software\alt-shift-fix\OriginalHotkeys
//! and put back whenever the program exits.

use crate::wide::{from_w, w};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW,
    RegSetKeyValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_SETLANGTOGGLE, SPIF_SENDCHANGE, SystemParametersInfoW,
};

const TOGGLE: &str = r"Keyboard Layout\Toggle";
const APP_KEY: &str = r"Software\alt-shift-fix";
const RECORD: &str = r"Software\alt-shift-fix\OriginalHotkeys";
pub const NAMES: [&str; 3] = ["Hotkey", "Language Hotkey", "Layout Hotkey"];
const OFF: &str = "3";

pub type Values = [Option<String>; 3];

fn read(subkey: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w(subkey).as_ptr(),
            w(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (r == ERROR_SUCCESS).then(|| from_w(&buf))
}

fn write(subkey: &str, name: &str, value: &str) -> bool {
    let data = w(value);
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w(subkey).as_ptr(),
            w(name).as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if r != ERROR_SUCCESS {
        crate::log::error(format!("cannot write HKCU\\{subkey}\\{name}: error {r}"));
    }
    r == ERROR_SUCCESS
}

fn delete(subkey: &str, name: &str) {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, w(subkey).as_ptr(), w(name).as_ptr()) };
}

fn key_exists(subkey: &str) -> bool {
    let mut h: HKEY = null_mut();
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w(subkey).as_ptr(), 0, KEY_READ, &mut h) };
    if r == ERROR_SUCCESS {
        unsafe { RegCloseKey(h) };
    }
    r == ERROR_SUCCESS
}

fn create_key(subkey: &str) -> bool {
    let mut h: HKEY = null_mut();
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w(subkey).as_ptr(),
            0,
            null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null_mut(),
            &mut h,
            null_mut(),
        )
    };
    if r == ERROR_SUCCESS {
        unsafe { RegCloseKey(h) };
    }
    r == ERROR_SUCCESS
}

/// Tell Windows to reread the hotkey settings now instead of at next sign-in.
fn apply() {
    unsafe { SystemParametersInfoW(SPI_SETLANGTOGGLE, 0, null_mut(), SPIF_SENDCHANGE) };
}

pub fn current() -> Values {
    NAMES.map(|n| read(TOGGLE, n))
}

pub fn recorded() -> Option<Values> {
    key_exists(RECORD).then(|| NAMES.map(|n| read(RECORD, n)))
}

/// Folder of the AutoHotkey version (v1.x).
fn legacy_dir() -> Option<std::path::PathBuf> {
    Some(std::path::Path::new(&std::env::var_os("LOCALAPPDATA")?).join("AltShiftFix"))
}

/// Values recorded by the AutoHotkey version (v1.x) in original-hotkeys.json:
/// {"Hotkey": null, "Language Hotkey": "1", ...}.
fn legacy_record() -> Option<Values> {
    let text = std::fs::read_to_string(legacy_dir()?.join("original-hotkeys.json")).ok()?;
    Some(NAMES.map(|name| {
        let rest = &text[text.find(&format!("\"{name}\""))? + name.len() + 2..];
        let rest = rest.trim_start().strip_prefix(':')?.trim_start();
        let rest = rest.strip_prefix('"')?; // null -> None
        Some(rest[..rest.find('"')?].to_string())
    }))
}

/// Record the user's settings once, before the first change. When there is
/// no record but all three values are already "3" while a copy runs, they
/// are that copy's, so record the Windows defaults instead. A record left by
/// the AutoHotkey version wins.
pub fn record_once() {
    if key_exists(RECORD) {
        return;
    }
    let values = legacy_record().unwrap_or_else(|| {
        let cur = current();
        // All "3" with a copy of this program (or of 1.x) running: its own
        // values, so the user's were the Windows defaults. With none
        // running, the user set "Not assigned" themselves; keep that.
        let ours = cur.iter().all(|v| v.as_deref() == Some(OFF))
            && (!crate::instance::others().is_empty()
                || !crate::instance::legacy_copies().is_empty()
                || legacy_dir().is_some_and(|d| d.exists()));
        if ours { [None, None, None] } else { cur }
    });
    if !create_key(RECORD) {
        crate::log::error("cannot create the hotkey record");
        return;
    }
    for (name, value) in NAMES.iter().zip(values.iter()) {
        if let Some(v) = value {
            write(RECORD, name, v);
        }
    }
    crate::log::debug(format!("recorded original hotkeys {values:?}"));
}

/// Turn the Windows hotkey off. Returns true when something had to change
/// (on later calls that means Windows Settings turned it back on).
pub fn disable() -> bool {
    let mut changed = false;
    for name in NAMES {
        if read(TOGGLE, name).as_deref() != Some(OFF) {
            write(TOGGLE, name, OFF);
            changed = true;
        }
    }
    if changed {
        apply();
    }
    changed
}

/// Put the recorded values back (a value recorded as missing is removed,
/// which means the Windows default).
pub fn restore(ours: bool) {
    // No record (it was deleted, or never written): put the Windows defaults
    // back only over "3" values this program set (`ours`: called by the
    // running copy, or by uninstall after it removed one); anything else is
    // the user's setting and stays.
    let values = match recorded() {
        Some(v) => v,
        None if ours && current().iter().all(|v| v.as_deref() == Some(OFF)) => [None, None, None],
        None => return,
    };
    for (name, value) in NAMES.iter().zip(values.iter()) {
        match value {
            Some(v) => {
                write(TOGGLE, name, v);
            }
            None => delete(TOGGLE, name),
        }
    }
    apply();
}

/// Uninstall: drop the record and the program's registry key.
pub fn forget() {
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, w(APP_KEY).as_ptr()) };
}
