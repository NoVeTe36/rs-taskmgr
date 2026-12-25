# Starts the program on the CI desktop, takes a picture of each page, and closes it like a user would.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Save-Screen([string]$Path) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save($Path)
    $graphics.Dispose(); $image.Dispose()
}

$app = Start-Process $Exe -PassThru
try {
    Start-Sleep 10
    Save-Screen "$Out/start.png"
    # To the filter, back to the last button in the column of pages, and press that.
    (New-Object -ComObject WScript.Shell).AppActivate($app.Id) | Out-Null
    [System.Windows.Forms.SendKeys]::SendWait('^f+{TAB}{ENTER}')
    Start-Sleep 3
    Save-Screen "$Out/startup.png"
    # And to the button above it.
    [System.Windows.Forms.SendKeys]::SendWait('^f+{TAB}+{TAB}{ENTER}')
    Start-Sleep 5
    Save-Screen "$Out/performance.png"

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
