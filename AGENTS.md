# AGENTS.md: alt-shift-fix

## What this is

An AutoHotkey v2 script that replaces the Windows input-language hotkey **Left/Right Alt + Shift**. Windows 11 misses many presses where both keys go down at the same moment (reported since 2024, not fixed by Microsoft). The script turns the Windows hotkey off (`HKCU\Keyboard Layout\Toggle` values set to `"3"`) and switches layouts itself by posting `WM_INPUTLANGCHANGEREQUEST` (0x50) to the focused window. Per-user install, no administrator rights, no window, no tray icon.

Status: v1.0.1. Verified on Windows 11 25H2 build 26200 with AutoHotkey 2.0.32 and the en-US + ru layouts (synthetic `SendInput` scenarios plus a couple of days of real use). Windows 10 is not tested.

## Facts an installer needs

| Item | Value |
|---|---|
| Runtime | AutoHotkey v2.0.x, installed per machine in the default folder. The script must run under `AutoHotkey64_UIA.exe` (UI Access build, only created when AutoHotkey is installed under Program Files). Default path: `C:\Program Files\AutoHotkey\v2\AutoHotkey64_UIA.exe`. Install dir is also in `HKLM\SOFTWARE\AutoHotkey` → `InstallDir`. |
| Install AutoHotkey | `winget install AutoHotkey.AutoHotkey` (ask the user first) |
| Files written | `%LOCALAPPDATA%\AltShiftFix\alt-shift-fix.ahk`, `%LOCALAPPDATA%\AltShiftFix\original-hotkeys.json`, per-user scheduled task `alt-shift-fix` (at sign-in; runs plain `AutoHotkey64.exe`, which hands over to the UIA build). Fallback when the task cannot be registered: Startup shortcut `Alt+Shift fix.lnk`. v1.0.0 used that shortcut; the installer removes it. |
| Files the script may write | `%LOCALAPPDATA%\AltShiftFix\alt-shift-fix.errors.log` (only on errors), `alt-shift-fix.log` (only with `/debug`) |
| Registry | `HKCU\Keyboard Layout\Toggle`: `Hotkey`, `Language Hotkey`, `Layout Hotkey` = `"3"` (REG_SZ) while the script runs. It sets them at start and restores the values from `original-hotkeys.json` (or removes them) on exit, then calls `SystemParametersInfo(SPI_SETLANGTOGGLE)`. |
| Needs from the user | consent to install AutoHotkey if missing; nothing else |
| Process | `AutoHotkey64_UIA.exe` with the script path as argument. Its command line may be unreadable from a normal process (UI Access); do not identify it by command line. |

## Install procedure

1. Preflight:
   - `Test-Path "$env:ProgramFiles\AutoHotkey\v2\AutoHotkey64_UIA.exe"`. If false, tell the user AutoHotkey v2 is missing and ask before running `winget install AutoHotkey.AutoHotkey` (default scope and folder). Re-check afterwards.
   - `Get-WinUserLanguageList` should list at least two keyboard layouts; with one there is nothing to switch.
2. Get the files: either clone the repository or download the latest release zip and `SHA256SUMS.txt` from `https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest`, check the hash, and unpack.
3. Run `install.ps1` from the unpacked folder, for example:
   `powershell -NoProfile -ExecutionPolicy Bypass -File <folder>\install.ps1`
   (use `-NoStart` to install without starting).
4. Verify: the installer prints `Running. The Windows Alt+Shift hotkey is off; the script switches layouts now.` and exits 0. Independently: `Get-Process AutoHotkey64_UIA` exists, the three `Toggle` values are `3`, and `%LOCALAPPDATA%\AltShiftFix\alt-shift-fix.errors.log` does not exist. Ask the user to press Alt and Shift together in a text field and confirm the layout changes.
5. Tell the user how to uninstall (below) and that the Windows Ctrl+Shift / grave-accent language hotkeys are off while the script runs.

## Operate

| Goal | Command |
|---|---|
| Uninstall and restore Windows settings | `powershell -NoProfile -ExecutionPolicy Bypass -File <folder>\uninstall.ps1` |
| Restart the script | run `install.ps1` again (it replaces the running copy) |
| Stop without uninstalling | `& "$env:ProgramFiles\AutoHotkey\v2\AutoHotkey64_UIA.exe" "$env:LOCALAPPDATA\AltShiftFix\alt-shift-fix.ahk" /exit` |
| Log every key event | stop it, then start the same command with `/debug` instead of `/exit`; read `alt-shift-fix.log` next to the script. Delete the log afterwards: it records key codes. |
| Run the behaviour tests | with the script running and exactly two layouts: `.\tests\scenarios.ps1 -Rounds 3` from a PowerShell window; expect `done: 0 failures` |

## Troubleshooting

| Symptom | Likely cause | What to do |
|---|---|---|
| Alt+Shift does nothing at all | script not running while the Windows hotkey is still off (v1.0.0 after a reboot, or the process was killed) | check `Get-Process AutoHotkey64_UIA` and the `alt-shift-fix` task; run `install.ps1` again |
| Every press seems ignored, indicator blinks | Windows hotkey back on, so both switch | check the `Toggle` values; restarting the script re-applies `3` |
| Installer: `AutoHotkey64_UIA.exe not found` | AutoHotkey v1, a portable copy, or a non-default folder | install AutoHotkey v2 with the default options |
| Works everywhere except one app | that app ignores `WM_INPUTLANGCHANGEREQUEST` (possible for Start menu search, some UWP or console windows) | record the app name; Win+Space still works there |
| `alt-shift-fix.errors.log` appears | runtime error in the script; it was logged instead of shown | read the log, fix the script, keep the no-dialog rule |
| AltGr+Shift does not switch | layout with AltGr: Windows reports it as Ctrl+Alt | expected, same as Windows; use the left Alt |

## Safety rules for agents

- The script runs on every key event. Never add `MsgBox`, `ToolTip`, `TrayTip` or anything else that shows a window, and keep `OnError(LogError)` returning 1. A bug that shows a dialog would show one per keystroke.
- Test changes on the user's machine only with the script started hidden and stop it immediately if `MainWindowTitle` of the AutoHotkey process is non-empty or `alt-shift-fix.errors.log` appears.
- `tests/scenarios.ps1` sends real key events to the foreground window. Do not run it while the user is typing or playing; check the foreground process first.
- Never use `#SingleInstance Force` or `Prompt`: when it cannot close another copy (a UI Access copy) it shows a dialog. The script closes other copies itself in `CloseOtherCopies`.
- Do not uninstall other AutoHotkey scripts or kill `AutoHotkey*.exe` processes broadly: users often run several scripts.
- Do not change `HKCU\Keyboard Layout\Toggle` outside `install.ps1`/`uninstall.ps1` and the script itself; `original-hotkeys.json` is the only record of the user's previous settings.
- Debug logs contain key codes typed by the user. Do not share them without stripping them first.

## Repository map

| Path | Purpose |
|---|---|
| `alt-shift-fix.ahk` | the script: `CloseOtherCopies`, `DisableSystemHotkey`/`RestoreSystemHotkey` (OnExit), chord state machine (`KeyDown`, `KeyUp`), `ResyncKeys` (lost key-ups), `RefreshHook`, `SwitchLayout` |
| `install.ps1` | per-user install, records original hotkeys, sign-in task, start and self-check |
| `uninstall.ps1` | stop via `/exit`, remove task, shortcut and files, restore hotkeys, `SPI_SETLANGTOGGLE` |
| `tests/scenarios.ps1` | 12 synthetic chord scenarios via `SendInput` |
| `llms.txt` | short index for agents |

Brittle constants: virtual-key codes `0xA0/0xA1` (Shift), `0xA4/0xA5` (Alt), blockers `0xA2/0xA3/0x5B/0x5C`; message `0x50`; `SPI_SETLANGTOGGLE = 0x5B`; registry value `"3"` = not assigned.

## Develop and release

1. Edit `alt-shift-fix.ahk`. Validate without running: `& "$env:ProgramFiles\AutoHotkey\v2\AutoHotkey64.exe" /ErrorStdOut /validate .\alt-shift-fix.ahk` (exit code 0).
2. Start it hidden with `/debug`, send one harmless key (F24), confirm no window and no error log, then run `tests/scenarios.ps1` twice: alone, and with a second AutoHotkey script running that has a keyboard hotkey (for example `$#+s::Send "{PrintScreen}"`). A second hook changes which injected keys this script sees; v1.0.0 broke only in that setup.
3. Test `install.ps1` → `install.ps1` again → `uninstall.ps1` and check that the `Toggle` values return to what they were.
4. Release: zip `alt-shift-fix.ahk`, `install.ps1`, `uninstall.ps1`, `README.md`, `AGENTS.md`, `LICENSE`, `tests/` as `alt-shift-fix-vX.Y.Z.zip`, write `SHA256SUMS.txt`, `gh release create vX.Y.Z`.
