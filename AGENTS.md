# AGENTS.md: alt-shift-fix

## What this is

A native Windows program (Rust, one exe, static C runtime, nothing else to install) that replaces the Windows input-language hotkey **Left/Right Alt + Shift**. Windows 11 misses many presses where both keys go down at the same moment (reported since 2024, not fixed by Microsoft). The program turns the Windows hotkey off (`HKCU\Keyboard Layout\Toggle` values set to `"3"`) and switches layouts itself by posting `WM_INPUTLANGCHANGEREQUEST` (0x50) to the focused window. No window, no tray icon, no network access.

Status: v2.0.0 (Rust). Versions 1.x were an AutoHotkey v2 script; `install` removes them. Verified on Windows 11 25H2 build 26200 with the en-US + ru layouts. Windows 10 is not tested. Release builds are not code-signed until the SignPath Foundation application is approved ([CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)).

## Facts an installer needs

| Item | Value |
|---|---|
| Download | `alt-shift-fix.exe` and `SHA256SUMS.txt` from `https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest` |
| Install modes | **admin** (default when the user is an administrator): `C:\Program Files\alt-shift-fix\alt-shift-fix.exe`, scheduled task with RunLevel HighestAvailable, one UAC prompt at install. **user** (standard users, or `install --user`): `%LOCALAPPDATA%\Programs\alt-shift-fix\alt-shift-fix.exe`, normal rights; Alt+Shift does not switch while an elevated window is in front. |
| Autostart | scheduled task `alt-shift-fix-<user SID>`, one per user (`status` prints the name; 2.0.0 betas and 1.x used `alt-shift-fix`, which `install` deletes): triggers at sign-in, at unlock and every 5 minutes; action `alt-shift-fix.exe run --ensure`, which exits at once when a copy is running. Task priority 4 (normal). |
| Registry | `HKCU\Keyboard Layout\Toggle`: `Hotkey`, `Language Hotkey`, `Layout Hotkey` = `"3"` while it runs. The user's values are recorded once in `HKCU\Software\alt-shift-fix\OriginalHotkeys` (a missing value means "was not set") and restored on exit, sign-out, shutdown and while the workstation is locked. |
| Logs | `errors.log`, `debug.log` (only with `run --debug`; contains key codes) in `%LOCALAPPDATA%\alt-shift-fix`, or `<install dir>\logs` for an elevated (admin mode) copy. Rotated at 1 MB. |
| Process | `alt-shift-fix.exe`, hidden window of class `AltShiftFix.Main`, mutex `Local\AltShiftFix.Instance`. An admin-mode copy runs elevated; stop it with `alt-shift-fix.exe stop` (registered message `AltShiftFix.Exit`, allowed through UIPI), which waits until it has exited and restored the settings. |
| Needs from the user | approval of the download, and of the UAC prompt in admin mode |
| Where to run it | in the signed-in user's desktop session (a terminal on that PC). Over SSH or from a service, `install`, `uninstall` and `stop` refuse (exit 1) and `status` reports `Running: unknown` (exit 2), because the running copy cannot be seen from there. |

## Install procedure

1. Preflight: `Get-WinUserLanguageList` should list at least two keyboard layouts; with one there is nothing to switch.
2. Download `alt-shift-fix.exe` and `SHA256SUMS.txt` from the latest release into a new empty folder, and check the SHA-256 (`Get-FileHash`). Then `Unblock-File` the exe.
3. Run `& <folder>\alt-shift-fix.exe install | Out-Host` (pipe the output: PowerShell does not wait for a GUI-subsystem exe otherwise). Use `install --user` to avoid the UAC prompt and the elevated mode.
4. Verify: it prints `Running. The Windows Alt+Shift hotkey is off; alt-shift-fix switches layouts now.` and exits 0. Independently: `alt-shift-fix.exe status | Out-Host` shows a pid, the three `Toggle` values are `"3"`, and no error log. Ask the user to press Alt and Shift together in a text field and confirm the layout changes.
5. Tell the user how to uninstall (below) and that the Windows Ctrl+Shift / grave-accent language hotkeys are off while it runs.

## Operate

| Goal | Command |
|---|---|
| Uninstall and restore Windows settings | `& "$env:ProgramFiles\alt-shift-fix\alt-shift-fix.exe" uninstall \| Out-Host` (user mode: `%LOCALAPPDATA%\Programs\alt-shift-fix\alt-shift-fix.exe`) |
| Update | run `install` from the new exe; it stops the running copy and replaces the file |
| State | `alt-shift-fix.exe status \| Out-Host` |
| Stop for a while | `alt-shift-fix.exe stop` (the task starts it again within 5 minutes; uninstall to stop for good) |
| Log every key event | `alt-shift-fix.exe stop`, then `alt-shift-fix.exe run --debug`; read `debug.log`; delete it afterwards, it records key codes. A copy started by hand runs with the rights of the caller. |
| Unit tests | `cargo test` |
| Behaviour tests | with it running and exactly two layouts: `.\tests\scenarios.ps1 -Rounds 3` from a PowerShell window in front; expect `0 failures` |

## Troubleshooting

| Symptom | Likely cause | What to do |
|---|---|---|
| Alt+Shift does nothing at all | not running while the Windows hotkey is still off (killed; it comes back within 5 minutes) | `status`; `schtasks /Run /TN <task name from status>` |
| Every press seems ignored, indicator blinks | Windows hotkey back on, so both switch | it re-applies `"3"` within 30 s; `status` shows the values |
| Works except in windows run as administrator | user-mode install | `install` as an administrator (without `--user`) |
| Works everywhere except one app | that app ignores `WM_INPUTLANGCHANGEREQUEST` (possible for Start menu search, some UWP or console windows) | `run --debug`, three presses there; `debug.log` shows `switch` and `result` lines; Win+Space still works there |
| `errors.log` appears | runtime error (logged, never shown) | read it |
| The task's Last Result is `0x800710E0` (-2147020576) | the 5-minute trigger was skipped because the copy is already running (IgnoreNew) | normal |
| No switch in the On-Screen Keyboard or another UI Access tool | Windows does not let other programs drive those windows | expected; Win+Space works there |
| AltGr+Shift does not switch | layout with AltGr: Windows reports it as Ctrl+Alt | expected, same as Windows; use the left Alt |
| SmartScreen warns about the exe | unsigned release | check the SHA-256, then *More info > Run anyway* |

## Safety rules for agents

- The program runs on every key event. Never add a `MessageBox` or anything else that shows a window to `run` mode; keep panics caught and logged. A dialog in the hook path would show one per keystroke. The only message box is the result of a double-click (no arguments, no console); commands started by other programs stay silent.
- Every child process the program starts must be hidden (`CREATE_NO_WINDOW`).
- `tests/scenarios.ps1` sends real key events to the foreground window. Do not run it while the user is typing or playing; check the foreground process and the idle time first.
- Do not kill `alt-shift-fix.exe` and leave it dead: the Windows hotkey stays off until it restarts. Use `stop` or `uninstall`.
- Do not change `HKCU\Keyboard Layout\Toggle` or `HKCU\Software\alt-shift-fix` outside the program: the record is the only copy of the user's previous settings.
- Debug logs contain key codes typed by the user. Do not share them without stripping them first.

## Repository map

| Path | Purpose |
|---|---|
| `src/chord.rs` | the chord state machine, no Windows calls, unit tests |
| `src/app.rs` | `run`: hidden window, keyboard hook, timers (lost key-ups and dead hook, reinstall, settings, switch check), lock screen, sign-out |
| `src/layout.rs` | focused window, layout list, `WM_INPUTLANGCHANGEREQUEST` |
| `src/hotkeys.rs` | `Toggle` registry values: record, disable, restore |
| `src/instance.rs` | single copy (mutex, exit message), the 1.x AutoHotkey copies |
| `src/setup.rs` | install, uninstall, status, the scheduled task, elevation |
| `src/log.rs` | `errors.log`, `debug.log` |
| `tests/scenarios.ps1` | 12 synthetic chord scenarios via `SendInput` |
| `.github/workflows/build.yml` | CI: clippy, tests, build; draft release and SignPath signing on tags |

Brittle constants: virtual-key codes `0xA0/0xA1` (Shift), `0xA4/0xA5` (Alt), blockers `0xA2/0xA3/0x5B/0x5C`, mask key `0xE8`; message `0x50`; `SPI_SETLANGTOGGLE = 0x5B`; registry value `"3"` = not assigned; fake Shift events around numpad keys carry `SCANCODE_SIMULATED` (0x200) in the scan code, while a real right Shift carries `LLKHF_EXTENDED`.

## Develop and release

1. `cargo clippy --release --all-targets -- -D warnings` and `cargo test`.
2. Run the build without installing: `alt-shift-fix.exe stop`, then start `target\release\alt-shift-fix.exe run --debug` from a copy outside `target` (a running exe blocks the next build). Confirm no window and no `errors.log`, then run `tests/scenarios.ps1` twice: alone, and with a second program that has a low-level keyboard hook running (for example an AutoHotkey script with `$#+s::Send "{PrintScreen}"`).
3. Test `install`, `install` again, `status`, `stop`, `uninstall`, and check that the `Toggle` values return to what they were.
4. Release: bump the version in `Cargo.toml`, tag `vX.Y.Z` and push the tag. CI builds, signs (once SignPath is set up) and drafts the release with `alt-shift-fix.exe` and `SHA256SUMS.txt`; publish the draft by hand.
