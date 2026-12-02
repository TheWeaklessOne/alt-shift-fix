# alt-shift-fix: reliable Alt+Shift keyboard layout switching on Windows 11

Windows 11 often ignores **Alt+Shift** when you press both keys at the same time: the input language does not change, or the indicator blinks and flips back. Pressing them one after the other works, so the fault is easy to miss and hard to get used to. Microsoft has not fixed it; people have reported it on [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/a/12721564) and [Tech Community](https://techcommunity.microsoft.com/discussions/windows11/windows-11-language-switch-hot-keys-dont-always-work-or-work-slowly-/4105408) since 2024.

alt-shift-fix is a small Windows program (one exe, nothing else to install) that takes over Alt+Shift. It turns the Windows hotkey off and switches the layout itself, with the same rules as Windows, so you keep pressing Alt+Shift the way you always did.

Русское описание ниже: [по-русски](#по-русски).

## Three ways in

- **Install it yourself:** see [Install](#install).
- **Let your AI agent install it:** paste this into Claude Code, Codex, Cursor or another agent that can run PowerShell on your PC:

  ```text
  Install alt-shift-fix from https://github.com/TheWeaklessOne/alt-shift-fix on this Windows PC.
  Read AGENTS.md in that repository and follow its install procedure.
  When done, tell me how to check that it works and how to uninstall it.
  ```
- **You are an agent:** read [AGENTS.md](AGENTS.md).

## What it does

| You press | Windows 11 | alt-shift-fix |
|---|---|---|
| Alt and Shift at the same moment | often nothing | switches |
| Hold Alt, tap Shift (or the reverse) | switches | switches when you release either key |
| Hold Shift, tap Alt several times | switches on each tap | switches on each tap |
| Alt+Shift+Tab, Alt+Shift+F and other shortcuts | no switch | no switch: a new key while the chord is held cancels it |
| Ctrl+Alt+Shift, Win+Alt+Shift | no switch | no switch |
| Alt+Shift while W is held in a game | not compared | switches: keys held from before do not count, and neither does their auto-repeat |

It works with the left and right Alt and either Shift and cycles through all installed layouts in the order of `GetKeyboardLayoutList`. With two layouts this is the same as Windows; with three or more, or two layouts of one language, the order can differ from the Windows hotkey, which steps through languages. It sends the change straight to the focused window with `WM_INPUTLANGCHANGEREQUEST`, checks 80 ms later that the window took it, and asks again if not. It does not go through Win+Space, which uses the same unreliable Windows switcher. No window, no tray icon, no mouse hook.

## Install

You need Windows 11 (tested on 25H2) or Windows 10 (not tested). Download `alt-shift-fix.exe` from [Releases](https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest) and double-click it, or run `alt-shift-fix.exe install` in a terminal.

The exe is not code-signed yet (signing through [SignPath Foundation](CODE_SIGNING_POLICY.md) is being set up), so Windows SmartScreen may warn about a downloaded copy. Check its SHA-256 against `SHA256SUMS.txt` from the same release, then choose *More info > Run anyway*. This PowerShell command downloads the latest release, checks the hash and installs:

```powershell
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $release = Invoke-RestMethod https://api.github.com/repos/TheWeaklessOne/alt-shift-fix/releases/latest
  $dir = Join-Path $env:TEMP 'alt-shift-fix'
  New-Item -ItemType Directory -Force $dir | Out-Null
  foreach ($name in 'alt-shift-fix.exe', 'SHA256SUMS.txt') {
    $asset = $release.assets | Where-Object name -eq $name
    Invoke-WebRequest $asset.browser_download_url -OutFile (Join-Path $dir $name) -UseBasicParsing
  }
  $exe = Join-Path $dir 'alt-shift-fix.exe'
  $expected = (Get-Content (Join-Path $dir 'SHA256SUMS.txt') | Where-Object { $_ -match 'alt-shift-fix\.exe' }) -split '\s+' | Select-Object -First 1
  if (-not $expected -or (Get-FileHash $exe -Algorithm SHA256).Hash -ne $expected) { throw 'SHA-256 mismatch, not installing.' }
  Unblock-File $exe
  & $exe install | Out-Host
}
```

What `install` does depends on your account:

- **Administrator** (most home PCs): copies the exe to `C:\Program Files\alt-shift-fix` and registers a scheduled task that runs it with your full rights, so it also switches layouts in windows run as administrator. Windows asks once for permission (UAC) during install, never at sign-in.
- **Standard user**, or `install --user`: copies it to `%LOCALAPPDATA%\Programs\alt-shift-fix` and runs it with normal rights. Windows does not let a normal program watch or drive windows run as administrator, so Alt+Shift does not switch while one of those is in front.

Either way the task starts it when you sign in. It also fires when you unlock the PC and every 5 minutes, and starts the program again only if it is not running, so a crash does not leave you without Alt+Shift.

If you used version 1.x (the AutoHotkey script), `install` stops it and removes its files and Startup shortcut. AutoHotkey itself stays installed.

When it prints `Running.`, press Alt and Shift together a few times in any text field.

## Commands

| Command | What it does |
|---|---|
| `alt-shift-fix install [--user]` | install and start (see above); run it again to update |
| `alt-shift-fix uninstall` | stop it, remove the task and files, give Alt+Shift back to Windows with your previous settings |
| `alt-shift-fix status` | what is installed and running, the hotkey settings, the error log |
| `alt-shift-fix stop` | stop it; the task starts it again within 5 minutes or at sign-in |
| `alt-shift-fix run --debug` | run it in this session and log every key event to `debug.log` |

The installed exe is in `C:\Program Files\alt-shift-fix` (administrator install) or `%LOCALAPPDATA%\Programs\alt-shift-fix`. To uninstall:

```powershell
& "$env:ProgramFiles\alt-shift-fix\alt-shift-fix.exe" uninstall | Out-Host
```

PowerShell does not wait for a windowless program unless its output is piped, hence `| Out-Host`.

## Good to know

- **The Windows hotkey is off while it runs.** It sets `HKCU\Keyboard Layout\Toggle` (`Hotkey`, `Language Hotkey`, `Layout Hotkey`) to `3` (not assigned), because both handling Alt+Shift would switch twice. It records your previous values the first time and puts them back when it exits, at sign-out and shutdown, and while the PC is locked (its keyboard hook does not see the lock screen). This also turns off the Ctrl+Shift and grave-accent options in *Settings > Time & language > Typing > Advanced keyboard settings > Input language hot keys*. Win+Space keeps working. If Windows Settings turns the hotkey back on, it is turned off again within 30 seconds.
- **Right Alt on layouts with AltGr** (German, French, Polish and others): Windows reports AltGr as Ctrl+Alt, so AltGr+Shift does not switch, just like the Windows hotkey. Use the left Alt.
- **Shift+Alt+drag** (column selection in VS Code and other editors) switches the layout when you let go, as Windows does. There is no mouse hook on purpose: with a high polling-rate mouse it would sit on every movement.
- **Games with anti-cheat:** it reads keys with a low-level keyboard hook, sends one unassigned key (`0xE8`) when you let go of Alt after pressing Shift and then Alt, so the app does not open its menu as it would after a lone Alt press, and posts the layout change to the focused window. Some anti-cheat systems dislike any keyboard hook. Check your game's rules.
- **Logs:** `errors.log` (and `debug.log` with `--debug`) in `%LOCALAPPDATA%\alt-shift-fix`, or in `logs` next to the exe for an administrator install. `debug.log` records key codes: delete it when you are done.
- **Windows that even an administrator copy cannot reach:** the On-Screen Keyboard and a few other accessibility tools run with UI Access; Windows does not let other programs drive them. Win+Space works there.
- **Several users on one PC:** each user installs it for themselves; each gets their own sign-in task (`alt-shift-fix-<user SID>`) and their own settings. An administrator install shares the exe in Program Files, and `uninstall` keeps that folder while other users still use it.
- **Not tested:** the Start menu search box, classic console windows (conhost), UWP apps such as Settings and Calculator. If switching does not work somewhere, open an issue with the app name and, if you can, a `--debug` log of three presses there.

## How it was tested

On Windows 11 25H2 (build 26200), English (US) and Russian layouts:

- With synthetic key events (`SendInput`), the Windows hotkey missed 3 of 72 simultaneous presses, and switching through Win+Space missed 9 of 50. By hand it failed much more often; the test only shows the fault is in Windows, not in the keyboard.
- The chord rules are unit tests in [src/chord.rs](src/chord.rs): run `cargo test`.
- [tests/scenarios.ps1](tests/scenarios.ps1) sends the cases from the table above as real key events, with a second AutoHotkey script running (another keyboard hook changed which events version 1.0.0 saw): on 2.0.0, 143 of 144 over four runs; the one miss was right Alt+Shift in the first round of a run, which version 1.x showed too. 100 fast chords in five press orders: 100 of 100.
- `install` over version 1.x and over itself, `install --user` and back, `uninstall`; a killed process brought back by the task.
- Not tested yet: a real lock screen, two users on one PC, Windows 10.

## How it works

A hidden window and a low-level keyboard hook (`WH_KEYBOARD_LL`) on one thread. The hook passes each key event to a small state machine ([src/chord.rs](src/chord.rs)) and returns at once; the switch itself runs from the message loop right after. The chord arms when the second of Alt and Shift goes down while Windows reports no Ctrl or Win key held (asking Windows rather than trusting what the hook saw keeps key remappers such as PowerToys working), and the layout switches as soon as either key is released, unless another key went down in between. A timer clears keys whose release was lost (for example behind a UAC prompt), and the hook is reinstalled every 30 seconds, or at once when Windows reports a held Alt or Shift the hook never saw: Windows silently drops slow low-level hooks. The program runs at above-normal priority for the same reason. Errors go to `errors.log`; it never shows a dialog.

## Build from source

```powershell
cargo build --release
cargo test
```

The exe is `target\release\alt-shift-fix.exe`. Release builds come from [GitHub Actions](.github/workflows/build.yml).

## Credits

- Reports and workarounds by users in the [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/a/12721564) and [Tech Community](https://techcommunity.microsoft.com/discussions/windows11/windows-11-language-switch-hot-keys-dont-always-work-or-work-slowly-/4105408) threads, and the [Habr article](https://habr.com/ru/articles/1018742/) with an AutoHotkey workaround.
- [MOP3E/LangSwitcher](https://github.com/MOP3E/LangSwitcher) for the idea of sending the request to the focused control so dialogs switch too.
- Written with [Claude Code](https://claude.com/claude-code) (Anthropic's AI coding agent), reviewed and tested by the author.

## License

[MIT](LICENSE).

## По-русски

В Windows 11 переключение раскладки по **Alt+Shift** часто не срабатывает, если нажать обе клавиши одновременно: язык не меняется или индикатор мигает и возвращается обратно. По очереди нажимать работает. Microsoft это не чинит.

alt-shift-fix: маленькая программа (один exe без зависимостей), которая выключает системный хоткей и переключает раскладку сама, по тем же правилам, что и Windows: одновременное нажатие, «держу Shift, тапаю Alt» (переключает на каждом тапе), отмена при Alt+Shift+Tab и других сочетаниях, Ctrl+Alt+Shift не трогает. Окон и иконки в трее нет.

Установка: скачайте `alt-shift-fix.exe` из [Releases](https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest) и запустите его двойным щелчком или командой `alt-shift-fix.exe install`, либо вставьте в PowerShell команду из раздела [Install](#install). Пока exe не подписан, SmartScreen может предупредить: сверьте SHA-256 с `SHA256SUMS.txt` и нажмите «Подробнее» > «Выполнить в любом случае». Администратору программа ставится в Program Files и работает и в окнах, запущенных от администратора (один запрос UAC при установке). На одном ПК каждый пользователь ставит её себе сам. Удаление: `alt-shift-fix.exe uninstall`, он вернёт прежние настройки Windows. Версию 1.x на AutoHotkey установщик удаляет сам.

Пока программа работает, системные сочетания для смены языка (включая Ctrl+Shift и Ё) выключены, Win+Space работает. При выходе, выходе из системы и на экране блокировки она возвращает их обратно. Правый Alt на раскладках с AltGr не переключает, как и в самой Windows.
