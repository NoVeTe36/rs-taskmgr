# Measures the window: memory, CPU, handles and connections of the program as people get it, then
# the start and the frames of the one built with the feature `measure`. Only reads and presses keys
# in the window it has started. Leave mouse and keyboard alone while it runs.
param(
    # Folder with rs-taskmgr.exe, rs-taskmgr-measure.exe and tm-bench.exe.
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Out,
    # The first measurement, and each of the others.
    [int]$LongSeconds = 600, [int]$ShortSeconds = 60, [int]$Runs = 10
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
'@
$minimize = 6; $restore = 9
$bench = Join-Path $Bin 'tm-bench.exe'

function Invoke-Bench([string]$Name, [string[]]$Arguments) {
    Write-Host "== $Name"
    $result = & $bench @Arguments
    if ($LASTEXITCODE) { throw "tm-bench $Name ended with $LASTEXITCODE" }
    $result | Tee-Object (Join-Path $Out "$Name.txt")
}
function Watch-App([string]$Name, [int]$Seconds) {
    # What the last change has caused is over by then.
    Start-Sleep 3
    Invoke-Bench $Name @('watch', '--pid', $app.Id, '--seconds', $Seconds, '--out', (Join-Path $Out "$Name.json"))
}
function Send-Keys([string]$Keys) {
    [void][Win.Api]::SetForegroundWindow($window)
    Start-Sleep 1
    if ([Win.Api]::GetForegroundWindow() -ne $window) { throw 'another window has the keyboard' }
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
}

"$env:NUMBER_OF_PROCESSORS logical processors, $((Get-Process).Count) processes" |
    Tee-Object (Join-Path $Out 'machine.txt')
# Before the window, which may wake up an adapter that sleeps.
Invoke-Bench 'gpus' @('gpus')
$app = Start-Process (Join-Path $Bin 'rs-taskmgr.exe') -PassThru
$cover = $null
try {
    Start-Sleep 5
    $app.Refresh()
    $window = $app.MainWindowHandle
    if ($window -eq [IntPtr]::Zero) { throw 'no window' }
    Watch-App 'two-seconds' $LongSeconds
    # From the filter box, Tab goes to "1 giây", "2 giây" and "Tạm dừng".
    Send-Keys '^f{TAB}{ENTER}'
    Watch-App 'one-second' $ShortSeconds

    $cover = New-Object System.Windows.Forms.Form -Property @{ WindowState = 'Maximized'; TopMost = $true; Text = 'rs-taskmgr: measuring' }
    $cover.Show(); [System.Windows.Forms.Application]::DoEvents()
    Watch-App 'covered' $ShortSeconds
    $cover.Close(); $cover = $null

    [void][Win.Api]::ShowWindow($window, $minimize)
    Watch-App 'minimized' $ShortSeconds
    [void][Win.Api]::ShowWindow($window, $restore)
    Send-Keys '^f{TAB}{TAB}{TAB}{ENTER}'
    Watch-App 'paused' $ShortSeconds
}
finally {
    if ($cover) { $cover.Close() }
    if (-not $app.HasExited) { [void]$app.CloseMainWindow() }
    if (-not $app.WaitForExit(10000)) { $app.Kill() }
}

$measured = Join-Path $Bin 'rs-taskmgr-measure.exe'
Invoke-Bench 'open' @('open', '--exe', $measured, '--runs', $Runs)
Invoke-Bench 'scroll' @('scroll', '--exe', $measured, '--seconds', 10)
Invoke-Bench 'scroll-stalled' @('scroll', '--exe', $measured, '--seconds', 10, '--stall-source')
Invoke-Bench 'views' @('views', '--rows', 5000)
