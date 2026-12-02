//! install / uninstall / status.
//!
//! Two install modes:
//! - "admin" (default when the user is an administrator): the exe goes to
//!   Program Files and the sign-in task runs it with the user's full rights,
//!   so it also sees keys and switches layouts in windows run as
//!   administrator. One UAC prompt at install, none at sign-in.
//! - "user" (standard users, or `install --user`): the exe goes to
//!   %LOCALAPPDATA%\Programs; it does not work while an elevated window is in
//!   front, as Windows does not let a normal process watch or drive it.
//!
//! Either way a per-user scheduled task starts it at sign-in: items in the
//! Startup folder can start minutes later.

use crate::wide::w;
use crate::{hotkeys, instance, log};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevationType,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub const TASK: &str = "alt-shift-fix";
const EXE: &str = "alt-shift-fix.exe";
// TOKEN_ELEVATION_TYPE values
const ELEVATION_FULL: TOKEN_ELEVATION_TYPE = 2;
const ELEVATION_LIMITED: TOKEN_ELEVATION_TYPE = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Admin,
    User,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Admin => "admin",
            Mode::User => "user",
        }
    }
    pub fn dir(self) -> PathBuf {
        match self {
            Mode::Admin => PathBuf::from(
                std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()),
            )
            .join("alt-shift-fix"),
            Mode::User => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
                .join(r"Programs\alt-shift-fix"),
        }
    }
    fn run_level(self) -> &'static str {
        match self {
            Mode::Admin => "HighestAvailable",
            Mode::User => "LeastPrivilege",
        }
    }
}

fn elevation_type() -> TOKEN_ELEVATION_TYPE {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return 1;
        }
        let mut t: TOKEN_ELEVATION_TYPE = 1;
        let mut len = 0u32;
        GetTokenInformation(
            token,
            TokenElevationType,
            (&mut t as *mut TOKEN_ELEVATION_TYPE).cast(),
            std::mem::size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut len,
        );
        CloseHandle(token);
        t
    }
}

pub fn is_elevated() -> bool {
    elevation_type() == ELEVATION_FULL
}

/// An administrator who can elevate (or already is elevated).
pub fn is_admin() -> bool {
    matches!(elevation_type(), ELEVATION_FULL | ELEVATION_LIMITED)
}

/// errors.log of a copy installed in `mode` (see log::data_dir).
fn errors_log(mode: Mode) -> PathBuf {
    match mode {
        Mode::Admin => mode.dir().join(r"logs\errors.log"),
        Mode::User => log::data_dir_for(false).join("errors.log"),
    }
}

fn hidden(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

fn schtasks(args: &[&str]) -> Result<String, String> {
    let out = hidden(Command::new("schtasks.exe").args(args))
        .output()
        .map_err(|e| e.to_string())?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.trim().to_string())
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn current_user() -> String {
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let user = std::env::var("USERNAME").unwrap_or_default();
    if domain.is_empty() {
        user
    } else {
        format!("{domain}\\{user}")
    }
}

/// Task definition. It starts the program at sign-in, and also at unlock and
/// every 5 minutes so a copy that died comes back; `run --ensure` exits at once
/// when a copy is running, and IgnoreNew skips the start while the task's own
/// copy runs. Priority 4 = normal: the default (7) starts the program
/// below normal priority, and a starved hook gets skipped by Windows under load.
fn task_xml(exe: &Path, mode: Mode) -> String {
    let user = xml_escape(&current_user());
    let exe = xml_escape(&exe.to_string_lossy());
    let level = mode.run_level();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Alt+Shift keyboard layout switch (alt-shift-fix)</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger>
    <SessionStateChangeTrigger><Enabled>true</Enabled><StateChange>SessionUnlock</StateChange><UserId>{user}</UserId></SessionStateChangeTrigger>
    <TimeTrigger><Enabled>true</Enabled><StartBoundary>2026-01-01T00:00:00</StartBoundary><Repetition><Interval>PT5M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition></TimeTrigger>
  </Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>run --ensure</Arguments></Exec></Actions>
</Task>
"#
    )
}

fn register_task(exe: &Path, mode: Mode) -> Result<(), String> {
    let xml = task_xml(exe, mode);
    let path = std::env::temp_dir().join(format!("alt-shift-fix-task-{}.xml", std::process::id()));
    // schtasks wants UTF-16 with a BOM for an XML that says UTF-16.
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let r = schtasks(&[
        "/Create",
        "/TN",
        TASK,
        "/XML",
        &path.to_string_lossy(),
        "/F",
    ]);
    let _ = std::fs::remove_file(&path);
    r.map(|_| ())
}

pub fn task_command() -> Option<PathBuf> {
    let xml = schtasks(&["/Query", "/TN", TASK, "/XML"]).ok()?;
    let start = xml.find("<Command>")? + "<Command>".len();
    let end = xml[start..].find("</Command>")? + start;
    Some(PathBuf::from(xml[start..end].replace("&amp;", "&")))
}

fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", TASK]).is_ok()
}

/// Remove what the AutoHotkey version (v1.x) installed. Its running copy is
/// stopped by instance::become_single / stop_running (it restores the
/// hotkeys on exit); here: the Startup shortcut and its folder.
fn remove_legacy(report: &mut Vec<String>) {
    if let Some(startup) = std::env::var_os("APPDATA") {
        let lnk = Path::new(&startup)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup\Alt+Shift fix.lnk");
        if lnk.exists() && std::fs::remove_file(&lnk).is_ok() {
            report.push("Removed the v1.0.0 Startup shortcut.".into());
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let dir = Path::new(&local).join("AltShiftFix");
        if dir.exists() {
            for _ in 0..10 {
                if std::fs::remove_dir_all(&dir).is_ok() {
                    report.push(format!(
                        "Removed the AutoHotkey version from {}.",
                        dir.display()
                    ));
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Copy the running exe to the install folder, register the task. Runs
/// elevated in admin mode.
fn install_files(mode: Mode, report: &mut Vec<String>) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = mode.dir();
    let target = dir.join(EXE);
    // A running installed copy holds its exe open; stop it first. Its exit
    // restores the hotkeys, the new copy turns them off again.
    instance::stop_running()?;
    if !same_file(&me, &target) {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let mut last = String::new();
        let mut copied = false;
        for _ in 0..10 {
            match std::fs::copy(&me, &target) {
                Ok(_) => {
                    copied = true;
                    break;
                }
                Err(e) => last = e.to_string(),
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if !copied {
            return Err(format!("cannot copy to {}: {last}", target.display()));
        }
    }
    // The other mode's copy, if this is a switch between modes.
    let other = if mode == Mode::Admin {
        Mode::User
    } else {
        Mode::Admin
    };
    if other.dir().join(EXE).exists() && (other == Mode::User || is_elevated()) {
        let _ = std::fs::remove_dir_all(other.dir());
    }
    register_task(&target, mode).map_err(|e| format!("cannot register the sign-in task: {e}"))?;
    report.push(format!(
        "Installed to {} ({} mode).",
        target.display(),
        mode.name()
    ));
    report.push(format!(
        "Starts at sign-in via the scheduled task '{TASK}'."
    ));
    remove_legacy(report);
    Ok(target)
}

/// Run this exe elevated with `args`, wait for it, return its exit code and
/// the lines it wrote to the report file.
fn run_elevated(args: &str) -> Result<(u32, Vec<String>), String> {
    let report =
        std::env::temp_dir().join(format!("alt-shift-fix-report-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&report);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let params = format!("{args} --report \"{}\"", report.display());
    let (verb, file, params_w) = (w("runas"), w(&me), w(&params));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params_w.as_ptr();
    info.nShow = SW_HIDE;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(format!(
            "elevation refused or failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    let lines = std::fs::read_to_string(&report)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let _ = std::fs::remove_file(&report);
    Ok((code, lines))
}

pub fn write_report(path: Option<&str>, lines: &[String]) {
    if let Some(p) = path {
        let _ = std::fs::write(p, lines.join("\n"));
    }
}

fn start_task() -> Result<(), String> {
    schtasks(&["/Run", "/TN", TASK]).map(|_| ())
}

/// Wait up to `secs` for exactly one running copy.
fn wait_running(secs: u64) -> bool {
    for _ in 0..secs * 10 {
        if instance::windows()
            .iter()
            .any(|x| x.class == instance::CLASS)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// `install [--user]`. `elevated_step` is the part run through UAC.
pub fn install(
    force_user: bool,
    elevated_step: bool,
    report_path: Option<&str>,
    out: &mut Vec<String>,
) -> i32 {
    let mode = if force_user || !is_admin() {
        Mode::User
    } else {
        Mode::Admin
    };
    if elevated_step || mode == Mode::User || is_elevated() {
        if let Err(e) = install_files(mode, out) {
            out.push(format!("Install failed: {e}"));
            write_report(report_path, out);
            return 1;
        }
        if elevated_step {
            write_report(report_path, out);
            return 0;
        }
    } else {
        match run_elevated("install --elevated-step") {
            Ok((code, lines)) => {
                out.extend(lines);
                if code != 0 {
                    return 1;
                }
            }
            Err(e) => {
                out.push(format!("Install failed: {e}"));
                return 1;
            }
        }
    }
    if let Err(e) = start_task() {
        out.push(format!("Installed, but could not start it now: {e}"));
        return 1;
    }
    let running = wait_running(5);
    std::thread::sleep(Duration::from_millis(500));
    let off = hotkeys::current().iter().all(|v| v.as_deref() == Some("3"));
    let errors = errors_log(mode);
    if running && off {
        out.push(
            "Running. The Windows Alt+Shift hotkey is off; alt-shift-fix switches layouts now."
                .into(),
        );
        if errors.exists() {
            out.push(format!(
                "Note: {} exists from an earlier run.",
                errors.display()
            ));
        }
        0
    } else {
        out.push(format!(
            "Check failed: running={running}, Windows hotkey off={off}. See {}.",
            errors.display()
        ));
        1
    }
}

/// `uninstall`: stop, remove the task and files, give Alt+Shift back to Windows.
pub fn uninstall(elevated_step: bool, report_path: Option<&str>, out: &mut Vec<String>) -> i32 {
    let installed = task_command();
    let admin_install = installed
        .as_ref()
        .is_some_and(|p| p.starts_with(Mode::Admin.dir()))
        || Mode::Admin.dir().join(EXE).exists();
    if admin_install && !is_elevated() && !elevated_step {
        match run_elevated("uninstall --elevated-step") {
            Ok((code, lines)) => {
                out.extend(lines);
                if code != 0 {
                    return 1;
                }
            }
            Err(e) => {
                out.push(format!("Uninstall failed: {e}"));
                return 1;
            }
        }
    } else {
        if let Err(e) = instance::stop_running() {
            out.push(format!("Uninstall failed: {e}"));
            write_report(report_path, out);
            return 1;
        }
        if task_exists()
            && let Err(e) = schtasks(&["/Delete", "/TN", TASK, "/F"])
        {
            out.push(format!("Could not remove the scheduled task: {e}"));
        }
        for mode in [Mode::Admin, Mode::User] {
            if mode == Mode::Admin && !is_elevated() {
                continue;
            }
            remove_dir_later(&mode.dir(), out);
        }
        remove_legacy(out);
        if elevated_step {
            write_report(report_path, out);
            return 0;
        }
    }
    hotkeys::restore();
    hotkeys::forget();
    let _ = std::fs::remove_dir_all(log::data_dir_for(false));
    out.push("Uninstalled. Alt+Shift is handled by Windows again.".into());
    0
}

/// Remove an install folder. When this exe runs from it, Windows keeps the
/// file locked until the process ends, so a hidden helper deletes it a few
/// seconds later.
fn remove_dir_later(dir: &Path, out: &mut Vec<String>) {
    if !dir.exists() {
        return;
    }
    if std::fs::remove_dir_all(dir).is_ok() {
        out.push(format!("Removed {}.", dir.display()));
        return;
    }
    let script = format!(
        "ping -n 4 127.0.0.1 >nul & rmdir /s /q \"{}\"",
        dir.display()
    );
    match hidden(Command::new("cmd.exe").args(["/d", "/c", &script])).spawn() {
        Ok(_) => out.push(format!(
            "{} will be removed in a few seconds.",
            dir.display()
        )),
        Err(e) => out.push(format!("Could not remove {}: {e}", dir.display())),
    }
}

pub fn status(out: &mut Vec<String>) -> i32 {
    match task_command() {
        Some(p) => out.push(format!("Installed: {} (task '{TASK}')", p.display())),
        None => out.push("Installed: no sign-in task".into()),
    }
    let running: Vec<u32> = instance::windows()
        .iter()
        .filter(|x| x.class == instance::CLASS)
        .map(|x| x.pid)
        .collect();
    out.push(format!(
        "Running: {}",
        if running.is_empty() {
            "no".into()
        } else {
            format!("pid {running:?}")
        }
    ));
    let legacy = instance::legacy_copies();
    if !legacy.is_empty() {
        out.push(format!(
            "AutoHotkey version running: pid {:?}",
            legacy.iter().map(|x| x.pid).collect::<Vec<_>>()
        ));
    }
    let cur = hotkeys::current();
    out.push(format!("Windows hotkey settings (Toggle): {cur:?}"));
    out.push(format!("Recorded originals: {:?}", hotkeys::recorded()));
    let logs: Vec<String> = [Mode::Admin, Mode::User]
        .map(errors_log)
        .into_iter()
        .filter(|p| p.exists())
        .map(|p| p.display().to_string())
        .collect();
    out.push(format!(
        "Error log: {}",
        if logs.is_empty() {
            "none".into()
        } else {
            logs.join(", ")
        }
    ));
    if running.is_empty() { 1 } else { 0 }
}
