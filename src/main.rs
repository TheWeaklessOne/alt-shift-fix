//! alt-shift-fix: reliable Alt+Shift keyboard layout switching on Windows 11.
//!
//! Windows 11 drops many Alt+Shift presses where both keys go down at the
//! same moment. This program turns the Windows hotkey off while it runs and
//! switches layouts itself with the same rules (see chord.rs).
//!
//! A GUI-subsystem program, so starting it never opens a console window.
//! Commands print to the console they were started from, if any.

#![windows_subsystem = "windows"]

mod app;
mod chord;
mod hotkeys;
mod instance;
mod layout;
mod log;
mod setup;
mod wide;

use wide::w;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
};

const USAGE: &str = "\
alt-shift-fix: reliable Alt+Shift keyboard layout switching

  alt-shift-fix install [--user]   install for this user and start (admin mode when you are an administrator)
  alt-shift-fix uninstall          stop, remove, and give Alt+Shift back to Windows
  alt-shift-fix status             show what is installed and running
  alt-shift-fix stop               stop the running copy (it starts again within 5 minutes or at sign-in)
  alt-shift-fix run [--debug]      run in this session (the sign-in task does this)

Started without arguments (double-click), it installs and shows the result.";

fn print_lines(lines: &[String]) {
    for l in lines {
        println!("{l}");
    }
}

fn message_box(text: &str, ok: bool) {
    let title = w("alt-shift-fix");
    let flags = MB_OK | if ok { MB_ICONINFORMATION } else { MB_ICONERROR };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            w(text).as_ptr(),
            title.as_ptr(),
            flags,
        )
    };
}

fn main() {
    log::install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let report = value("--report");
    let command = args.first().map(String::as_str).unwrap_or("");

    if command == "run" {
        // The sign-in task also fires on unlock and every 5 minutes to
        // restart a copy that died; with --ensure it leaves a running copy
        // alone (one started by hand with --debug, for example).
        if has("--ensure")
            && instance::windows()
                .iter()
                .any(|x| x.class == instance::CLASS)
        {
            std::process::exit(0);
        }
        if !instance::on_user_desktop() {
            // Over SSH or from a service: no keys to see, and a copy here
            // would fight the user's over the hotkey settings.
            println!("`run` works only in the signed-in user's desktop session; not running.");
            std::process::exit(1);
        }
        log::set_debug(has("--debug"));
        std::process::exit(app::run());
    }

    // Commands: print to the calling console when there is one. A
    // double-click has none; then the result goes to a message box.
    let redirected = unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        !h.is_null() && h != INVALID_HANDLE_VALUE
    };
    let console = redirected || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0;
    let elevated_step = has("--elevated-step");
    let mut out = Vec::new();
    let needs_desktop = matches!(command, "install" | "" | "uninstall" | "stop" | "--exit");
    let code = match command {
        _ if needs_desktop && !instance::on_user_desktop() => {
            out.push(
                "Run this in the signed-in user's desktop session, not over SSH or from a service: from here the running copy cannot be seen or stopped."
                    .into(),
            );
            1
        }
        "install" | "" => setup::install(has("--user"), elevated_step, report, &mut out),
        "uninstall" => setup::uninstall(elevated_step, value("--task"), report, &mut out),
        "status" => setup::status(&mut out),
        "stop" | "--exit" => match instance::stop_running() {
            Ok(0) => {
                out.push("Not running.".into());
                0
            }
            Ok(_) => {
                out.push(
                    "Stopped. The Windows Alt+Shift hotkey is back until it starts again.".into(),
                );
                0
            }
            Err(e) => {
                out.push(e);
                1
            }
        },
        "help" | "--help" | "-h" | "/?" => {
            out.push(USAGE.into());
            0
        }
        other => {
            out.push(format!("Unknown command '{other}'.\n\n{USAGE}"));
            2
        }
    };
    if elevated_step {
        // The non-elevated parent prints the report.
    } else if console {
        print_lines(&out);
    } else if command.is_empty() && !out.is_empty() && instance::on_user_desktop() {
        // Only a double-click gets a box; a command started by another
        // program without a console stays silent (the exit code tells).
        message_box(&out.join("\n"), code == 0);
    }
    std::process::exit(code);
}
