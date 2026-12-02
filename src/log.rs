//! Logging to files only: the program never shows a window or a console.
//! errors.log gets every error and panic; debug.log gets key events and
//! switches when started with --debug (it records key codes: delete it after use).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static DEBUG: AtomicBool = AtomicBool::new(false);

/// Where the logs go. An elevated copy (admin mode) writes next to its exe
/// in Program Files: a folder a normal process could change would let it
/// redirect the elevated writes with links.
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| data_dir_for(crate::setup::is_elevated()))
        .clone()
}

pub fn data_dir_for(elevated: bool) -> PathBuf {
    if elevated
        && let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("logs")))
    {
        return dir;
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("alt-shift-fix")
}

pub fn set_debug(on: bool) {
    DEBUG.store(on, Ordering::Relaxed);
}

pub fn debug_enabled() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

/// A log over this size is moved to <name>.log.old and started again.
const MAX_LOG: u64 = 1024 * 1024;

fn append(file: &str, line: &str) {
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(file);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", timestamp(), line);
    }
}

fn timestamp() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}.{:03}", t.as_secs(), t.subsec_millis())
}

pub fn debug(line: impl AsRef<str>) {
    if debug_enabled() {
        append("debug.log", line.as_ref());
    }
}

pub fn error(line: impl AsRef<str>) {
    append("errors.log", line.as_ref());
    debug(format!("ERROR {}", line.as_ref()));
}

/// Panics are logged instead of shown; the hook callback also catches them.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| error(format!("panic: {info}"))));
}
