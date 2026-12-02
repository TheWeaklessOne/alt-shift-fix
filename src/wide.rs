//! UTF-16 helpers for Windows calls.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

/// Null-terminated UTF-16 copy of `s`.
pub fn w(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// String from a UTF-16 buffer, up to the first null.
pub fn from_w(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// String from a null-terminated UTF-16 pointer returned by Windows.
///
/// # Safety
/// `p` must point to a null-terminated UTF-16 string.
pub unsafe fn from_pw(p: *const u16) -> String {
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}
