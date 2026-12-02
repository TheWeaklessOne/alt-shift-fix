# alt-shift-fix: reliable Alt+Shift keyboard layout switching on Windows 11

Windows 11 often ignores **Alt+Shift** when you press both keys at the same time: the input language does not change, or the indicator blinks and flips back. Pressing them one after the other works, so the fault is easy to miss and hard to get used to. Microsoft has not fixed it; people have reported it on [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/a/12721564) and [Tech Community](https://techcommunity.microsoft.com/discussions/windows11/windows-11-language-switch-hot-keys-dont-always-work-or-work-slowly-/4105408) since 2024.

alt-shift-fix is a small AutoHotkey v2 script that takes over Alt+Shift. It turns the Windows hotkey off and switches the layout itself, with the same rules as Windows, so you keep pressing Alt+Shift the way you always did.

Русское описание ниже: [по-русски](#по-русски).

## Three ways in

- **Install it yourself:** see [Install](#install).
- **Let your AI agent install it:** paste this into Claude Code, Codex, Cursor or another agent that can run PowerShell on your PC:

  ```text
  Install alt-shift-fix from https://github.com/TheWeaklessOne/alt-shift-fix on this Windows PC.
  Read AGENTS.md in that repository and follow its install procedure.
  Before installing, tell me whether AutoHotkey v2 is installed and ask me before installing it.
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
| Alt+Shift while W is held in a game | not compared | switches: keys held from before do not count |

It works with the left and right Alt and either Shift, cycles through all installed layouts in the order Windows lists them, and sends the change straight to the focused window with `WM_INPUTLANGCHANGEREQUEST`. It does not go through Win+Space, which uses the same unreliable Windows switcher. No window, no tray icon, no mouse hook.

## Install

You need Windows 11 (tested on 25H2) or Windows 10 (not tested) and [AutoHotkey v2](https://www.autohotkey.com/) installed in its default folder under Program Files. That gives the `AutoHotkey64_UIA.exe` build, which can also switch layouts in windows run as administrator. To install AutoHotkey:

```powershell
winget install AutoHotkey.AutoHotkey
```

Then either download `alt-shift-fix-<version>.zip` from [Releases](https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest), unpack it and run `install.ps1` in PowerShell, or paste this into PowerShell. It downloads the latest release, checks its SHA-256 and runs the installer. No administrator rights needed.

```powershell
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $release = Invoke-RestMethod https://api.github.com/repos/TheWeaklessOne/alt-shift-fix/releases/latest
  $zip = $release.assets | Where-Object name -like 'alt-shift-fix-*.zip' | Select-Object -First 1
  $sums = $release.assets | Where-Object name -eq 'SHA256SUMS.txt'
  $file = Join-Path $env:TEMP $zip.name
  Invoke-WebRequest $zip.browser_download_url -OutFile $file -UseBasicParsing
  Invoke-WebRequest $sums.browser_download_url -OutFile "$file.sha256" -UseBasicParsing
  $expected = (Get-Content "$file.sha256" | Where-Object { $_ -match [regex]::Escape($zip.name) }) -split '\s+' | Select-Object -First 1
  if (-not $expected -or (Get-FileHash $file -Algorithm SHA256).Hash -ne $expected) { throw 'SHA-256 mismatch, not installing.' }
  $dir = Join-Path $env:TEMP 'alt-shift-fix'
  Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
  Expand-Archive $file $dir
  Set-ExecutionPolicy -Scope Process Bypass -Force
  & (Join-Path $dir 'install.ps1')
}
```

The installer:

- copies the script to `%LOCALAPPDATA%\AltShiftFix`;
- saves your current language hotkey settings so the uninstaller can restore them;
- registers a per-user scheduled task `alt-shift-fix` that starts the script when you sign in, and starts it now. (Version 1.0.0 used a Startup-folder shortcut, which Windows can run minutes after sign-in; the installer removes it.)

When it prints `Running.`, press Alt and Shift together a few times in any text field.

## Uninstall

Run `uninstall.ps1` from the release folder, or:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\alt-shift-fix\uninstall.ps1"
```

It stops the script, removes the scheduled task and the `AltShiftFix` folder, and gives Alt+Shift back to Windows with your previous settings. Other AutoHotkey scripts are not touched.

## Good to know

- **The Windows hotkey is off while the script runs.** The script sets `HKCU\Keyboard Layout\Toggle` (`Hotkey`, `Language Hotkey`, `Layout Hotkey`) to `3` (not assigned) when it starts, because both handling Alt+Shift would switch twice, and puts your previous values back when it exits, including at sign-out and shutdown. So right after sign-in, before the script has started, the Windows hotkey works as usual. This also turns off the Ctrl+Shift and grave-accent options in *Settings > Time & language > Typing > Advanced keyboard settings > Input language hot keys*. Win+Space keeps working.
- **Right Alt on layouts with AltGr** (German, French, Polish and others): Windows reports AltGr as Ctrl+Alt, so AltGr+Shift does not switch, just like the Windows hotkey. Use the left Alt.
- **Shift+Alt+drag** (column selection in VS Code and other editors) switches the layout when you let go, as Windows does. The script has no mouse hook on purpose: with a high polling-rate mouse it would sit on every movement.
- **Games with anti-cheat:** the script only reads keys and never sends game input, but some anti-cheat systems dislike AutoHotkey running at all. Check your game's rules.
- **Not tested:** the Start menu search box, classic console windows (conhost), UWP apps such as Settings and Calculator. If switching does not work somewhere, open an issue with the app name.

## How it was tested

On Windows 11 25H2 (build 26200), AutoHotkey 2.0.32, English (US) and Russian layouts:

- With synthetic key events (`SendInput`), the Windows hotkey missed 3 of 72 simultaneous presses, and switching through Win+Space missed 9 of 50. By hand it failed much more often; this test only shows the fault is in Windows, not in the keyboard.
- The script passes all 12 scenarios in [tests/scenarios.ps1](tests/scenarios.ps1): the table above plus both Shift keys and right Alt. Since v1.0.1 they also run with a second AutoHotkey script active: in v1.0.0 another script's keyboard hook made this one see its own mask key as a new key press, so fast presses where Shift went down first were dropped.
- A couple of days of everyday typing and gaming on the author's PC. The Windows fault showed up the same way on two different keyboards before that.
- `install.ps1` and `uninstall.ps1`: install, reinstall and uninstall, checking that the original hotkey settings come back.

## How it works

The script uses an AutoHotkey `InputHook` (a low-level keyboard hook) to watch key events without blocking them. The chord arms when the second of Alt and Shift goes down while no Ctrl or Win key is held. The layout switches as soon as either key is released, unless another key was pressed in between. If Shift was held first, the script sends a masking key so the app does not treat the lone Alt press as a menu shortcut. A timer clears keys whose release was lost (for example behind a UAC prompt), and the hook is reinstalled every ten minutes while idle, because Windows silently drops slow low-level hooks. Errors go to `alt-shift-fix.errors.log` next to the script; the script never shows a dialog.

To see every event, start it with `/debug`; it then writes `alt-shift-fix.log` next to the script.

## Credits

- Reports and workarounds by users in the [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/a/12721564) and [Tech Community](https://techcommunity.microsoft.com/discussions/windows11/windows-11-language-switch-hot-keys-dont-always-work-or-work-slowly-/4105408) threads, and the [Habr article](https://habr.com/ru/articles/1018742/) with an AutoHotkey workaround.
- [MOP3E/LangSwitcher](https://github.com/MOP3E/LangSwitcher) for the idea of sending the request to the focused control so dialogs switch too.
- Written with [Claude Code](https://claude.com/claude-code) (Anthropic's AI coding agent), reviewed and tested by the author.

## License

[MIT](LICENSE).

## По-русски

В Windows 11 переключение раскладки по **Alt+Shift** часто не срабатывает, если нажать обе клавиши одновременно: язык не меняется или индикатор мигает и возвращается обратно. По очереди нажимать работает. Microsoft это не чинит.

alt-shift-fix: маленький скрипт на AutoHotkey v2, который выключает системный хоткей и переключает раскладку сам, по тем же правилам, что и Windows: одновременное нажатие, «держу Shift, тапаю Alt» (переключает на каждом тапе), отмена при Alt+Shift+Tab и других сочетаниях, Ctrl+Alt+Shift не трогает. Окон и иконки в трее нет.

Установка: поставьте [AutoHotkey v2](https://www.autohotkey.com/) (`winget install AutoHotkey.AutoHotkey`, папка по умолчанию), затем скачайте архив из [Releases](https://github.com/TheWeaklessOne/alt-shift-fix/releases/latest) и запустите `install.ps1` или вставьте в PowerShell команду из раздела [Install](#install). Удаление: `uninstall.ps1`, он вернёт прежние настройки Windows.

Пока скрипт работает, системные сочетания для смены языка (включая Ctrl+Shift и Ё) выключены, Win+Space работает. При выходе скрипт возвращает их обратно. Запускается он задачей планировщика сразу при входе в систему. Правый Alt на раскладках с AltGr не переключает, как и в самой Windows.
