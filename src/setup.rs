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

use crate::wide::from_pw;
use crate::wide::w;
use crate::{hotkeys, instance, log};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TOKEN_USER,
    TokenElevation, TokenElevationType, TokenUser,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// Task name before 2.0.0 (and of the AutoHotkey version): one name for
/// every user, so two users of one PC replaced each other's task.
const OLD_TASK: &str = "alt-shift-fix";
const TASK_PREFIX: &str = "alt-shift-fix-";
const EXE: &str = "alt-shift-fix.exe";

/// The sign-in task of this user: `alt-shift-fix-<user SID>`.
pub fn task_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| format!("{TASK_PREFIX}{}", user_sid()))
}

/// String SID of the user this process runs as.
fn user_sid() -> String {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return std::env::var("USERNAME").unwrap_or_default();
        }
        let mut buf = vec![0u64; 64]; // 512 bytes, aligned for TOKEN_USER
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return std::env::var("USERNAME").unwrap_or_default();
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s: *mut u16 = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut s) == 0 || s.is_null() {
            return std::env::var("USERNAME").unwrap_or_default();
        }
        let sid = from_pw(s);
        LocalFree(s.cast());
        sid
    }
}

/// Program Files of this (64-bit) program, from the shell, not from the
/// environment the caller passed in.
fn program_files() -> PathBuf {
    unsafe {
        let mut p: *mut u16 = null_mut();
        if SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut p) == 0 && !p.is_null()
        {
            let path = PathBuf::from(from_pw(p));
            CoTaskMemFree(p.cast());
            return path;
        }
        if !p.is_null() {
            CoTaskMemFree(p.cast());
        }
    }
    PathBuf::from(r"C:\Program Files")
}
// TOKEN_ELEVATION_TYPE value of an administrator's filtered token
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
            Mode::Admin => program_files().join("alt-shift-fix"),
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

/// Running with full administrator rights. TokenElevation, not the
/// elevation type: with UAC off or over SSH an administrator's token is
/// elevated while its type is "default".
pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut e as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// An administrator who can elevate (or already is elevated).
pub fn is_admin() -> bool {
    is_elevated() || elevation_type() == ELEVATION_LIMITED
}

/// errors.log of a copy installed in `mode` (see log::data_dir).
fn errors_log(mode: Mode) -> PathBuf {
    match mode {
        Mode::Admin => mode.dir().join(r"logs\errors.log"),
        Mode::User => {
            // An elevated copy logs next to its exe (log::data_dir); a
            // user-mode copy is elevated too when UAC is off.
            let beside = mode.dir().join(r"logs\errors.log");
            if beside.exists() {
                beside
            } else {
                log::data_dir_for(false).join("errors.log")
            }
        }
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
    // The SID, not DOMAIN\USERNAME from the environment the caller passed.
    let user = xml_escape(&user_sid());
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
    // Written next to the exe: in admin mode only administrators can write
    // there, unlike %TEMP%, which the user's other programs could swap.
    let path = exe.with_file_name("task.xml");
    // schtasks wants UTF-16 with a BOM for an XML that says UTF-16.
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let r = schtasks(&[
        "/Create",
        "/TN",
        task_name(),
        "/XML",
        &path.to_string_lossy(),
        "/F",
    ]);
    let _ = std::fs::remove_file(&path);
    r.map(|_| ())
}

fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(&xml[start..end])
}

/// Exe path of a task, if the task exists.
fn command_of(task: &str) -> Option<PathBuf> {
    let xml = schtasks(&["/Query", "/TN", task, "/XML"]).ok()?;
    Some(PathBuf::from(tag(&xml, "Command")?.replace("&amp;", "&")))
}

/// The pre-2.0 task `alt-shift-fix`, if it exists and runs as this user.
fn old_task_is_mine() -> bool {
    let Ok(xml) = schtasks(&["/Query", "/TN", OLD_TASK, "/XML"]) else {
        return false;
    };
    let Some(user) = tag(&xml, "UserId") else {
        return false;
    };
    let user = user.to_lowercase();
    let name = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    user == user_sid().to_lowercase()
        || user == current_user().to_lowercase()
        || (!name.is_empty() && user.rsplit('\\').next() == Some(name.as_str()))
}

/// Exe path of this user's sign-in task (or of the pre-2.0 one).
pub fn task_command() -> Option<PathBuf> {
    command_of(task_name()).or_else(|| {
        if old_task_is_mine() {
            command_of(OLD_TASK)
        } else {
            None
        }
    })
}

fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", task_name()]).is_ok()
}

/// Delete this user's pre-2.0 task, now replaced by the per-user one.
fn remove_old_task(report: &mut Vec<String>) {
    if old_task_is_mine() && schtasks(&["/Delete", "/TN", OLD_TASK, "/F"]).is_ok() {
        report.push(format!("Removed the old scheduled task '{OLD_TASK}'."));
    }
}

/// Sign-in tasks of other users of this PC that run the admin-mode copy.
/// Only an elevated process sees them all.
fn other_users_tasks() -> Vec<String> {
    let Ok(list) = schtasks(&["/Query", "/FO", "CSV", "/NH"]) else {
        return Vec::new();
    };
    let mut names: Vec<String> = list
        .lines()
        .filter_map(|l| l.split(',').next())
        .map(|n| n.trim_matches('"').trim_start_matches('\\').to_string())
        .filter(|n| n.starts_with(TASK_PREFIX) && n != task_name())
        .collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|n| command_of(n).is_some_and(|p| p.starts_with(Mode::Admin.dir())))
        .collect()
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
        let old = target.with_extension("exe.old");
        let _ = std::fs::remove_file(&old);
        let mut last = String::new();
        let mut copied = false;
        for attempt in 0..10 {
            match std::fs::copy(&me, &target) {
                Ok(_) => {
                    copied = true;
                    break;
                }
                Err(e) => last = e.to_string(),
            }
            // Still locked after a few tries: another user's copy runs it.
            // A running exe can be renamed, not overwritten; that copy keeps
            // the old file until it ends, the next install deletes it.
            if attempt == 3 && target.exists() && std::fs::rename(&target, &old).is_ok() {
                continue;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if !copied {
            return Err(format!("cannot copy to {}: {last}", target.display()));
        }
    }
    // The other mode's copy, if this is a switch between modes. Program
    // Files stays while other users' tasks start the copy there.
    let other = if mode == Mode::Admin {
        Mode::User
    } else {
        Mode::Admin
    };
    if other.dir().join(EXE).exists() {
        if other == Mode::User {
            // May be the folder this exe runs from: removed after it exits.
            remove_dir_later(&other.dir(), report);
        } else if !is_elevated() {
            report.push(format!(
                "Kept {}: removing it needs administrator rights (`uninstall` from an \
                 administrator account removes it).",
                other.dir().display()
            ));
        } else if other_users_tasks().is_empty() {
            remove_dir_later(&other.dir(), report);
        }
    }
    // A downloaded exe carries the "from the internet" mark; the installed
    // copy is the user's choice now, so drop it.
    let mut stream = target.clone().into_os_string();
    stream.push(":Zone.Identifier");
    let _ = std::fs::remove_file(PathBuf::from(stream));
    register_task(&target, mode).map_err(|e| format!("cannot register the sign-in task: {e}"))?;
    report.push(format!(
        "Installed to {} ({} mode).",
        target.display(),
        mode.name()
    ));
    report.push(format!(
        "Starts at sign-in via the scheduled task '{}'.",
        task_name()
    ));
    remove_old_task(report);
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
    // No shell error dialog if elevation fails; the error is reported here.
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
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
    schtasks(&["/Run", "/TN", task_name()]).map(|_| ())
}

/// Wait up to `secs` for a running copy in this session.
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
    if mode == Mode::User
        && !elevated_step
        && !is_elevated()
        && task_command().is_some_and(|p| p.starts_with(Mode::Admin.dir()))
    {
        // Its task runs with highest rights: a normal process can neither
        // replace nor delete it.
        out.push(
            "An administrator-mode install exists. Run `uninstall` first, then `install --user`."
                .into(),
        );
        return 1;
    }
    if !elevated_step {
        // Before anything stops a running copy (its exit restores the
        // record): a first install records the user's own settings here.
        hotkeys::record_once();
    }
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
                let empty = lines.is_empty();
                out.extend(lines);
                if code != 0 {
                    if empty {
                        out.push(format!(
                            "Install failed: the elevated step exited with code {code}."
                        ));
                    }
                    return 1;
                }
            }
            Err(e) => {
                out.push(format!("Install failed: {e}"));
                return 1;
            }
        }
    }
    // The task may have started the old build again while the files were
    // replaced (its 5-minute trigger); `run --ensure` would then keep it.
    if let Err(e) = instance::stop_running() {
        out.push(format!("Installed, but could not stop the old copy: {e}"));
        return 1;
    }
    if let Err(e) = start_task() {
        out.push(format!("Installed, but could not start it now: {e}"));
        return 1;
    }
    let running = wait_running(5);
    std::thread::sleep(Duration::from_millis(500));
    // While the PC is locked the copy leaves the Windows hotkey on until
    // unlock (an agent may install while the user is away).
    let locked = crate::app::session_locked() == Some(true);
    let off = locked || hotkeys::current().iter().all(|v| v.as_deref() == Some("3"));
    let errors = errors_log(mode);
    if running && off {
        out.push(if locked {
            "Running. The PC is locked: the Windows Alt+Shift hotkey goes off at unlock.".into()
        } else {
            "Running. The Windows Alt+Shift hotkey is off; alt-shift-fix switches layouts now."
                .into()
        });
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

/// `uninstall`: remove the task, stop, remove the files, give Alt+Shift
/// back to Windows.
///
/// In admin mode the Program Files part runs elevated. That step may run as
/// another administrator (a standard user who types an administrator's
/// password), so everything that belongs to the calling user (the task, the
/// user-mode folder, the 1.x files, the settings) is done here, not there.
pub fn uninstall(
    elevated_step: bool,
    caller_task: Option<&str>,
    report_path: Option<&str>,
    out: &mut Vec<String>,
) -> i32 {
    if elevated_step {
        // The calling user's task (named by the caller: this step may run as
        // another administrator), then the copy, then Program Files unless
        // other users' tasks still use it.
        if let Some(task) = caller_task.filter(|t| t.starts_with(TASK_PREFIX))
            && schtasks(&["/Query", "/TN", task]).is_ok()
            && let Err(e) = schtasks(&["/Delete", "/TN", task, "/F"])
        {
            out.push(format!("Could not remove the scheduled task: {e}"));
        }
        if let Err(e) = instance::stop_running() {
            out.push(format!("Uninstall failed: {e}"));
            write_report(report_path, out);
            return 1;
        }
        remove_program_files(out);
        write_report(report_path, out);
        return 0;
    }
    let installed = task_command().is_some()
        || Mode::User.dir().join(EXE).exists()
        || Mode::Admin.dir().join(EXE).exists()
        || !instance::others().is_empty()
        || !instance::legacy_copies().is_empty();
    // Elevate for an admin-mode task, and also to remove a Program Files
    // copy this user's task no longer points to (it is kept while other
    // users' tasks use it).
    let admin_install = task_command().is_some_and(|p| p.starts_with(Mode::Admin.dir()))
        || (is_admin() && Mode::Admin.dir().join(EXE).exists());
    // The task first: its 5-minute trigger must not start a new copy after
    // the running one is stopped. An admin-mode task (highest rights) can
    // only be deleted elevated: the elevated step does that one.
    let elevate = admin_install && !is_elevated();
    if !elevate
        && task_exists()
        && let Err(e) = schtasks(&["/Delete", "/TN", task_name(), "/F"])
    {
        out.push(format!("Could not remove the scheduled task: {e}"));
    }
    remove_old_task(out);
    if elevate {
        match run_elevated(&format!("uninstall --elevated-step --task {}", task_name())) {
            Ok((code, lines)) => {
                let empty = lines.is_empty();
                out.extend(lines);
                if code != 0 {
                    if empty {
                        out.push(format!(
                            "Uninstall failed: the elevated step exited with code {code}."
                        ));
                    }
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
            return 1;
        }
        if is_elevated() {
            remove_program_files(out);
        }
    }
    remove_dir_later(&Mode::User.dir(), out);
    remove_legacy(out);
    hotkeys::restore(installed);
    hotkeys::forget();
    let _ = std::fs::remove_dir_all(log::data_dir_for(false));
    out.push("Uninstalled. Alt+Shift is handled by Windows again.".into());
    0
}

/// Remove the admin-mode folder unless other users' tasks still start it.
fn remove_program_files(out: &mut Vec<String>) {
    let others = other_users_tasks();
    if others.is_empty() {
        remove_dir_later(&Mode::Admin.dir(), out);
    } else if Mode::Admin.dir().exists() {
        out.push(format!(
            "Kept {}: other users of this PC still use it (tasks {}).",
            Mode::Admin.dir().display(),
            others.join(", ")
        ));
    }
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
    // cmd does not understand the backslash-escaped quotes that arg()
    // writes, so the command line goes as is; the helper runs from %TEMP%
    // so it does not hold the folder open itself.
    let mut cmd = Command::new("cmd.exe");
    cmd.arg("/d")
        .arg("/c")
        .raw_arg(format!("\"{script}\""))
        .current_dir(std::env::temp_dir());
    match hidden(&mut cmd).spawn() {
        Ok(_) => out.push(format!(
            "{} will be removed in a few seconds.",
            dir.display()
        )),
        Err(e) => out.push(format!("Could not remove {}: {e}", dir.display())),
    }
}

pub fn status(out: &mut Vec<String>) -> i32 {
    match task_command() {
        Some(p) => out.push(format!(
            "Installed: {} (task '{}')",
            p.display(),
            task_name()
        )),
        None => out.push("Installed: no sign-in task".into()),
    }
    let running: Vec<u32> = instance::windows()
        .iter()
        .filter(|x| x.class == instance::CLASS)
        .map(|x| x.pid)
        .collect();
    let desktop = instance::on_user_desktop();
    out.push(format!(
        "Running: {}",
        if !desktop {
            "unknown (not in the user's desktop session, e.g. over SSH)".into()
        } else if running.is_empty() {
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
    if !desktop {
        2
    } else if running.is_empty() {
        1
    } else {
        0
    }
}
