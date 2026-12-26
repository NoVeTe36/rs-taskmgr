# Starts the program on the CI desktop, takes a picture of it and of the startup apps, and closes it like a user would.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes

function Save-Screen([string]$Path) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save($Path)
    $graphics.Dispose(); $image.Dispose()
}

function Press-Button([string]$Name) {
    $automation = [System.Windows.Automation.AutomationElement]
    $byName = New-Object System.Windows.Automation.PropertyCondition($automation::NameProperty, $Name)
    # The first question makes the window describe itself, which takes a moment.
    foreach ($try in 1..20) {
        $button = $automation::FromHandle($window).FindFirst('Descendants', $byName)
        if ($button) {
            # One that stays pressed is a switch for Windows.
            $pattern = $null
            if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke() }
            else { $button.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle() }
            return
        }
        Start-Sleep -Milliseconds 250
    }
    throw "no button '$Name'"
}

$app = Start-Process $Exe -PassThru
try {
    Start-Sleep 10
    Save-Screen "$Out/start.png"
    $app.Refresh()
    $window = $app.MainWindowHandle
    Press-Button 'Khởi động cùng Windows'
    Start-Sleep 3
    Save-Screen "$Out/startup.png"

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
