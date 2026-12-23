# Starts the program on the CI desktop, takes a picture, and closes it like a user would.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$app = Start-Process $Exe -PassThru
try {
    Start-Sleep 10
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save("$Out/start.png")
    $graphics.Dispose(); $image.Dispose()

    $app.Refresh()
    if ($app.HasExited) { throw "the program stopped with exit code $($app.ExitCode)" }
    if ($app.MainWindowTitle -ne 'rs-taskmgr') { throw "unexpected window '$($app.MainWindowTitle)'" }
    if (-not $app.CloseMainWindow()) { throw 'the window did not take the request to close' }
    if (-not $app.WaitForExit(10000)) { throw 'the program did not end after its window closed' }
    if ($app.ExitCode -ne 0) { throw "exit code $($app.ExitCode)" }
}
finally {
    if (-not $app.HasExited) { $app.Kill() }
}
