# Installs alt-shift-fix for the current user. No administrator rights needed.
# - copies alt-shift-fix.ahk to %LOCALAPPDATA%\AltShiftFix
# - remembers the current Windows language hotkey settings (uninstall.ps1 puts them back)
# - registers a per-user task that starts the script at sign-in, and starts it now
#   (items in the Startup folder can start minutes after sign-in)
# The script turns the Windows Alt+Shift hotkey off while it runs and gives it
# back when it exits.
[CmdletBinding()]
param(
    [switch]$NoStart   # install without starting it now
)
$ErrorActionPreference = 'Stop'

$source = Join-Path $PSScriptRoot 'alt-shift-fix.ahk'
$dest = Join-Path $env:LOCALAPPDATA 'AltShiftFix'
$script = Join-Path $dest 'alt-shift-fix.ahk'
$state = Join-Path $dest 'original-hotkeys.json'
$startup = [Environment]::GetFolderPath('Startup')
$shortcut = Join-Path $startup 'Alt+Shift fix.lnk'
$taskName = 'alt-shift-fix'
$toggleKey = 'HKCU:\Keyboard Layout\Toggle'
$toggleNames = 'Hotkey', 'Language Hotkey', 'Layout Hotkey'

function Find-AutoHotkeyUia {
    $dirs = @()
    foreach ($reg in 'HKLM:\SOFTWARE\AutoHotkey', 'HKCU:\SOFTWARE\AutoHotkey') {
        $dir = (Get-ItemProperty $reg -ErrorAction SilentlyContinue).InstallDir
        if ($dir) { $dirs += $dir }
    }
    $dirs += Join-Path $env:ProgramFiles 'AutoHotkey'
    foreach ($dir in $dirs) {
        $exe = Join-Path $dir 'v2\AutoHotkey64_UIA.exe'
        if (Test-Path $exe) { return $exe }
    }
    return $null
}

if (-not (Test-Path $source)) { throw "alt-shift-fix.ahk not found next to install.ps1 ($source)." }

$ahk = Find-AutoHotkeyUia
if (-not $ahk) {
    Write-Host 'AutoHotkey v2 is not installed (AutoHotkey64_UIA.exe not found).' -ForegroundColor Yellow
    Write-Host 'Install it from https://www.autohotkey.com/ or with:'
    Write-Host '    winget install AutoHotkey.AutoHotkey'
    Write-Host 'Keep the default install folder (Program Files): the UI Access build only works from there.'
    exit 1
}

New-Item -ItemType Directory -Force $dest | Out-Null

# Remember the hotkey settings once, before the script changes them, so a
# reinstall does not overwrite the real originals with the script's own value.
if (-not (Test-Path $state)) {
    $original = [ordered]@{}
    $props = Get-ItemProperty $toggleKey -ErrorAction SilentlyContinue
    foreach ($name in $toggleNames) {
        $original[$name] = if ($props -and $null -ne $props.$name) { [string]$props.$name } else { $null }
    }
    $original | ConvertTo-Json | Set-Content -Encoding UTF8 $state
}

Copy-Item $source $script -Force

# Start at sign-in with a per-user scheduled task: Startup-folder items can
# start minutes later. The task runs plain AutoHotkey64.exe, because the task
# service cannot start the UI Access build directly; the script hands itself
# over to AutoHotkey64_UIA.exe. The Startup shortcut is only a fallback.
$plainAhk = Join-Path (Split-Path $ahk) 'AutoHotkey64.exe'
$taskOk = $false
try {
    $user = "$env:USERDOMAIN\$env:USERNAME"
    $action = New-ScheduledTaskAction -Execute $plainAhk -Argument ('"' + $script + '"') -WorkingDirectory $dest
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
    $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries `
        -DontStopIfGoingOnBatteries -StartWhenAvailable
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal `
        -Settings $settings -Description 'Alt+Shift keyboard layout switch (alt-shift-fix)' -Force | Out-Null
    $taskOk = $true
} catch {
    Write-Host "Could not register the sign-in task ($($_.Exception.Message)); using the Startup folder instead." -ForegroundColor Yellow
}

if ($taskOk) {
    if (Test-Path $shortcut) { Remove-Item $shortcut -Force }   # left by v1.0.0
    Write-Host "Installed to $dest"
    Write-Host "Starts at sign-in via the scheduled task '$taskName'"
} else {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = $ahk
    $link.Arguments = '"' + $script + '"'
    $link.WorkingDirectory = $dest
    $link.Description = 'Alt+Shift keyboard layout switch (alt-shift-fix)'
    $link.Save()
    Write-Host "Installed to $dest"
    Write-Host "Starts with Windows via $shortcut"
}

if ($NoStart) { return }

# The script closes a copy that is already running before it starts.
Start-Process $ahk -ArgumentList ('"' + $script + '"')
Start-Sleep -Seconds 2

$props = Get-ItemProperty $toggleKey -ErrorAction SilentlyContinue
$hotkeyOff = $props -and ($toggleNames | Where-Object { $props.$_ -ne '3' }).Count -eq 0
$running = [bool](Get-Process AutoHotkey64_UIA -ErrorAction SilentlyContinue)
$errors = Join-Path $dest 'alt-shift-fix.errors.log'

if ($running -and $hotkeyOff -and -not (Test-Path $errors)) {
    Write-Host 'Running. The Windows Alt+Shift hotkey is off; the script switches layouts now.' -ForegroundColor Green
} else {
    Write-Host "Check failed: running=$running, windows hotkey off=$hotkeyOff, error log present=$(Test-Path $errors)" -ForegroundColor Yellow
    if (Test-Path $errors) { Get-Content $errors -Tail 5 }
    exit 1
}
