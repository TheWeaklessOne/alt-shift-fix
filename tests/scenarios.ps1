# Synthetic chord tests for alt-shift-fix (run it while alt-shift-fix runs).
# Sends Alt/Shift/Ctrl/F23/F24 key events with SendInput to the foreground window
# (normally the console you run this from) and checks how its keyboard layout
# changes. Needs exactly two layouts installed. A scenario during which the foreground window changes is skipped.
# Usage:  .\tests\scenarios.ps1 [-Rounds 3] [-Settle 250]
# Do not touch the keyboard while it runs. Each scenario ends with every key released.
param([int]$Rounds = 3, [int]$Settle = 250)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class K {
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KEYBDINPUT ki; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int cb);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
  public static INPUT Key(ushort vk, ushort sc, bool up, bool ext) { var x = new INPUT(); x.type = 1; x.ki.wVk = vk; x.ki.wScan = sc; x.ki.dwFlags = (up ? 2u : 0u) | (ext ? 1u : 0u); return x; }
  public static void Send(params INPUT[] a) { SendInput((uint)a.Length, a, Marshal.SizeOf(typeof(INPUT))); }
  public static IntPtr Fg() { return GetForegroundWindow(); }
  public static long Layout() { var h = GetForegroundWindow(); return GetKeyboardLayout(GetWindowThreadProcessId(h, IntPtr.Zero)).ToInt64() & 0xFFFF; }
}
"@
# vk, scan code, extended flag (set by a real keyboard for RShift and RAlt)
$keys = @{ A=@(0xA4,0x38,$false); S=@(0xA0,0x2A,$false); R=@(0xA1,0x36,$true); C=@(0xA2,0x1D,$false); X=@(0x87,0x76,$false); Y=@(0x86,0x6E,$false); B=@(0xA5,0x38,$true) }  # A=LAlt S=LShift R=RShift C=LCtrl X=F24 Y=F23 B=RAlt
function D($k) { [K]::Key($keys[$k][0], $keys[$k][1], $false, $keys[$k][2]) }
function U($k) { [K]::Key($keys[$k][0], $keys[$k][1], $true, $keys[$k][2]) }
function W { Start-Sleep -Milliseconds $Settle }
# Each step: keys to send in one batch ('+X' down, '-X' up), then '?' = check expected switch count so far.
$scen = [ordered]@{
  'together'                 = @(@('+A','+S'), @('-S','-A'), 1)
  'together, Alt up first'   = @(@('+S','+A'), @('-A','-S'), 1)
  'hold Shift, tap Alt'      = @(@('+S'), @('+A'), @('-A'), 'chk1', @('-S'), 1)
  'hold Alt, tap Shift'      = @(@('+A'), @('+S'), @('-S'), 'chk1', @('-A'), 1)
  'hold Shift, tap Alt x3'   = @(@('+S'), @('+A'), @('-A'), 'chk1', @('+A'), @('-A'), 'chk2', @('+A'), @('-A'), 'chk3', @('-S'), 3)
  'hold Alt, tap RShift x2'  = @(@('+A'), @('+R'), @('-R'), 'chk1', @('+R'), @('-R'), 'chk2', @('-A'), 2)
  'Alt+Shift+F24'            = @(@('+A'), @('+S'), @('+X'), @('-X'), @('-S'), @('-A'), 0)
  'Ctrl+Alt+Shift'           = @(@('+C'), @('+A'), @('+S'), @('-S'), @('-A'), @('-C'), 0)
  'Shift tap alone'          = @(@('+S'), @('-S'), 0)
  'F23 held, then chord'     = @(@('+Y'), @('+A','+S'), @('-S','-A'), @('-Y'), 1)
  'RAlt+Shift'               = @(@('+B','+S'), @('-S','-B'), 1)
  'both Shifts, RShift up, tap Alt' = @(@('+S'), @('+R'), @('-R'), @('+A'), @('-A'), 'chk1', @('-S'), 1)
}
$fail = 0; $skip = 0
foreach ($r in 1..$Rounds) {
  foreach ($name in $scen.Keys) {
    $steps = $scen[$name]; $fg = [K]::Fg(); $base = [K]::Layout(); $seen = 0; $prev = $base; $notes = @()
    foreach ($st in $steps) {
      if ($st -is [array]) {
        $batch = foreach ($k in $st) { if ($k[0] -eq '+') { D $k.Substring(1) } else { U $k.Substring(1) } }
        [K]::Send([K+INPUT[]]@($batch)); Start-Sleep -Milliseconds 40
      } elseif ($st -is [string]) {
        W; $now = [K]::Layout(); if ($now -ne $prev) { $seen++; $prev = $now }
        $want = [int]$st.Substring(3); if ($seen -ne $want) { $notes += "$st saw $seen" }
      } else {
        W; $now = [K]::Layout(); if ($now -ne $prev) { $seen++; $prev = $now }
        $expectOdd = $st % 2; $actualOdd = [int]($now -ne $base)
        if ([K]::Fg() -ne $fg) { $skip++; "SKIP r$r $name : the foreground window changed" }
        elseif ($expectOdd -ne $actualOdd -or $notes) { $fail++; "FAIL r$r $name : expected $st switches, layout {0:X4}->{1:X4} $($notes -join ',')" -f $base, $now }
      }
    }
  }
}
"done: $fail failures, $skip skipped over $Rounds rounds x $($scen.Count) scenarios"

