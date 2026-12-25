# Makes the setup program from a finished release build. Needs Inno Setup 6.
# With the thumbprint of a certificate, it also signs the program, the setup and the uninstaller.
param(
    [Parameter(Mandatory)][string]$Exe,
    # What the licences of third-party code ask to be handed on. Made by cargo about.
    [Parameter(Mandatory)][string]$Notices,
    [Parameter(Mandatory)][string]$Out,
    [string]$Thumbprint,
    [string]$TimestampUrl = 'http://time.certum.pl',
    # Only for tests, which need a newer version than there is.
    [string]$Version
)
$ErrorActionPreference = 'Stop'

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6.5 or later is not installed' }
$Notices = (Resolve-Path $Notices).Path
$Exe = (Resolve-Path $Exe).Path
$Out = (New-Item -ItemType Directory -Force $Out).FullName
if (-not $Version) { $Version = (Get-Item $Exe).VersionInfo.ProductVersion }

$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Exe))
if ($text.Contains('--autoscroll')) { throw 'this build is for measuring, not for people' }
if ($text -match 'VCRUNTIME\d+|MSVCP\d+') { throw "this build needs $($Matches[0]).dll, which a PC may not have" }

$work = Join-Path ([IO.Path]::GetTempPath()) "rs-taskmgr-setup-$PID"
New-Item -ItemType Directory $work | Out-Null
try {
    # A copy, so that signing leaves the build as it was.
    $copy = Join-Path $work 'rs-taskmgr.exe'
    Copy-Item $Exe $copy
    $options = @("/DAppVersion=$Version", "/DAppExe=$copy", "/DNotices=$Notices", "/DOutDir=$Out", '/Qp')
    if ($Thumbprint) {
        $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
            Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
        if (-not $signtool) { throw 'signtool.exe of the Windows SDK is not installed' }
        $sign = @('sign', '/sha1', $Thumbprint, '/fd', 'sha256', '/tr', $TimestampUrl, '/td', 'sha256')
        foreach ($try in 1..3) {
            & $signtool.FullName @sign $copy
            if ($LASTEXITCODE -eq 0) { break }
            # Most likely the server that vouches for the time.
            Start-Sleep 5
        }
        if ($LASTEXITCODE -ne 0) { throw 'the program was not signed' }
        # $q is a quotation mark and $f the file, for Inno Setup to fill in.
        $options += '/DSigned', ('/Ssign=$q' + $signtool.FullName + '$q ' + ($sign -join ' ') + ' $f')
    }
    & $iscc @options (Join-Path $PSScriptRoot 'rs-taskmgr.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }

    $setup = Join-Path $Out "rs-taskmgr-$Version-setup.exe"
    if ($Thumbprint) {
        & $signtool.FullName verify /pa /tw $copy $setup
        if ($LASTEXITCODE -ne 0) { throw 'a signature is not valid' }
    }
    $setup
}
finally {
    Remove-Item -Recurse -Force $work
}
