# Removes alt-shift-fix and gives the Alt+Shift hotkey back to Windows.
# - stops the running script
# - removes the sign-in task (or Startup shortcut) and %LOCALAPPDATA%\AltShiftFix
# - restores the language hotkey settings recorded by install.ps1
#   (or the Windows defaults if there is no record)
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'

$dest = Join-Path $env:LOCALAPPDATA 'AltShiftFix'
$script = Join-Path $dest 'alt-shift-fix.ahk'
$state = Join-Path $dest 'original-hotkeys.json'
$shortcut = Join-Path ([Environment]::GetFolderPath('Startup')) 'Alt+Shift fix.lnk'
$toggleKey = 'HKCU:\Keyboard Layout\Toggle'
$toggleNames = 'Hotkey', 'Language Hotkey', 'Layout Hotkey'

# Stop the script: a new copy started with /exit closes the running one and
# quits. Other AutoHotkey scripts are not touched.
$ahk = $null
if (Test-Path $shortcut) {
    $ahk = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
}
if (-not $ahk -or -not (Test-Path $ahk)) {
    $ahk = Join-Path $env:ProgramFiles 'AutoHotkey\v2\AutoHotkey64_UIA.exe'
}
if ((Test-Path $script) -and (Test-Path $ahk)) {
    Start-Process $ahk -ArgumentList ('"' + $script + '"'), '/exit'
    Start-Sleep -Seconds 2
}

if (Test-Path $shortcut) { Remove-Item $shortcut -Force }
if (Get-ScheduledTask -TaskName 'alt-shift-fix' -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName 'alt-shift-fix' -Confirm:$false
}

# Restore the hotkey settings. A value recorded as null did not exist before.
$original = $null
if (Test-Path $state) { $original = Get-Content $state -Raw | ConvertFrom-Json }
if (-not (Test-Path $toggleKey)) { New-Item $toggleKey -Force | Out-Null }
foreach ($name in $toggleNames) {
    $value = if ($original) { $original.$name } else { $null }
    if ($null -eq $value) {
        Remove-ItemProperty $toggleKey -Name $name -ErrorAction SilentlyContinue
    } else {
        Set-ItemProperty $toggleKey -Name $name -Value $value -Type String
    }
}
if (-not (Get-Item $toggleKey).Property) { Remove-Item $toggleKey -Force }

# Tell Windows to reread the hotkey settings now instead of at next sign-in.
Add-Type -Namespace AltShiftFix -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint action, uint uiParam, System.IntPtr pvParam, uint winIni);
'@
[void][AltShiftFix.Native]::SystemParametersInfo(0x5B, 0, [IntPtr]::Zero, 2)  # SPI_SETLANGTOGGLE, SPIF_SENDCHANGE

# The script's process keeps the folder as its working directory until it has quit.
for ($i = 0; (Test-Path $dest) -and $i -lt 10; $i++) {
    try { Remove-Item $dest -Recurse -Force } catch { Start-Sleep -Milliseconds 500 }
}
if (Test-Path $dest) {
    Write-Host "Could not remove $dest (still in use). Delete it after the next sign-in." -ForegroundColor Yellow
}

Write-Host 'Uninstalled. Alt+Shift is handled by Windows again.' -ForegroundColor Green
