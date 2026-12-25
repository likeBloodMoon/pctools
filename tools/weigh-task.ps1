# What PC Tools is weighed at: it is clicked through every page of the
# sidebar, twice, and left on the first one.
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Weigh -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out R r);
[StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
'@
$w = (Get-Process -Id $env:ONEMEG_PID).MainWindowHandle
$r = New-Object Weigh.Win+R; [void][Weigh.Win]::GetClientRect($w, [ref]$r)
function Click($x, $y) {
    $at = [IntPtr](($y -shl 16) -bor $x)
    foreach ($m in 0x200, 0x201, 0x202) { [void][Weigh.Win]::PostMessageW($w, $m, [IntPtr]([int]($m -eq 0x201)), $at); Start-Sleep -Milliseconds 40 }
}
foreach ($round in 1, 2) { for ($y = 90; $y -lt $r.B * 0.6; $y += 36) { Click 90 $y; Start-Sleep -Milliseconds 700 } }
Click 90 90
Start-Sleep 3
