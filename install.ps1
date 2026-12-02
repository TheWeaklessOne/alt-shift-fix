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

# Script paths of the running AutoHotkey scripts: each has a hidden main
# window titled "<script path> - AutoHotkey v<version>". Paths are returned in
# long form so they compare with -eq (case-insensitive in PowerShell).
Add-Type -Namespace AltShiftFix -Name Win -MemberDefinition @'
public delegate bool EnumProc(System.IntPtr hwnd, System.IntPtr lParam);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, System.IntPtr lParam);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(System.IntPtr hwnd, System.Text.StringBuilder s, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(System.IntPtr hwnd, System.Text.StringBuilder s, int n);
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern uint GetLongPathName(string path, System.Text.StringBuilder s, uint n);
'@
function Get-LongPath([string]$path) {
    $sb = New-Object System.Text.StringBuilder 32768
    if ([AltShiftFix.Win]::GetLongPathName($path, $sb, 32768)) { $sb.ToString() } else { $path }
}
function Get-RunningAhkScripts {
    $paths = New-Object System.Collections.ArrayList
    $callback = [AltShiftFix.Win+EnumProc] {
        param($hwnd, $lParam)
        $class = New-Object System.Text.StringBuilder 64
        [void][AltShiftFix.Win]::GetClassName($hwnd, $class, 64)
        if ($class.ToString() -eq 'AutoHotkey') {
            $title = New-Object System.Text.StringBuilder 1024
            [void][AltShiftFix.Win]::GetWindowText($hwnd, $title, 1024)
            if ($title.ToString() -match '^(.*) - AutoHotkey v') { [void]$paths.Add((Get-LongPath $Matches[1])) }
        }
        $true
    }
    [void][AltShiftFix.Win]::EnumWindows($callback, [IntPtr]::Zero)
    $paths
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
# If the record is missing while a copy of the script is running (deleted by
# hand, or a copy started from elsewhere), the current "3"s are the script's,
# not the user's: record the Windows defaults instead.
if (-not (Test-Path $state)) {
    $original = [ordered]@{}
    $props = Get-ItemProperty $toggleKey -ErrorAction SilentlyContinue
    foreach ($name in $toggleNames) {
        $original[$name] = if ($props -and $null -ne $props.$name) { [string]$props.$name } else { $null }
    }
    $allOff = ($toggleNames | Where-Object { $original[$_] -ne '3' }).Count -eq 0
    $copyRunning = [bool](Get-RunningAhkScripts | Where-Object { (Split-Path $_ -Leaf) -eq 'alt-shift-fix.ahk' })
    if ($allOff -and $copyRunning) {
        foreach ($name in $toggleNames) { $original[$name] = $null }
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
$self = Get-LongPath $script
$running = [bool](Get-RunningAhkScripts | Where-Object { $_ -eq $self })   # this script, not any AutoHotkey script
$errors = Join-Path $dest 'alt-shift-fix.errors.log'

if ($running -and $hotkeyOff -and -not (Test-Path $errors)) {
    Write-Host 'Running. The Windows Alt+Shift hotkey is off; the script switches layouts now.' -ForegroundColor Green
} else {
    Write-Host "Check failed: running=$running, windows hotkey off=$hotkeyOff, error log present=$(Test-Path $errors)" -ForegroundColor Yellow
    if (Test-Path $errors) { Get-Content $errors -Tail 5 }
    exit 1
}
