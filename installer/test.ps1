# Installs, updates and removes the program for real, so it is only for the build machine on GitHub.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This changes what is installed, and is only for GitHub.' }

$key = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{B1D94A37-7C0D-4E8B-8F26-0A6C95E3D214}_is1'
$usual = "$env:ProgramFiles/rs-taskmgr"
$links = @((Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'rs-taskmgr.lnk'), (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'rs-taskmgr.lnk'))
$work = Join-Path ([IO.Path]::GetTempPath()) "rs-taskmgr-test-$PID"
$version = (Get-Item $Exe).VersionInfo.ProductVersion

function Assert($what, $holds) {
    if (-not $holds) { throw "wrong: $what" }
    "ok: $what"
}

function Install($file, $more = @()) {
    (Start-Process $file (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $more) -Wait -PassThru).ExitCode
}

function Uninstall($folder) {
    Start-Process "$folder/unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
}

function Open-App($folder) {
    $app = Start-Process "$folder/rs-taskmgr.exe" -PassThru
    foreach ($try in 1..60) {
        Start-Sleep -Milliseconds 500
        $app.Refresh()
        if ($app.HasExited) { throw "the program stopped with exit code $($app.ExitCode)" }
        if ($app.MainWindowTitle -match '^rs-taskmgr$') { return $app }
    }
    $app.Kill()
    throw 'the program shows no window'
}

function Close-App($app) {
    $null = $app.CloseMainWindow()
    if (-not $app.WaitForExit(10000)) { $app.Kill(); throw 'the program did not close' }
}

function Assert-Gone($folder) {
    # The uninstaller deletes itself last, from a copy.
    foreach ($try in 1..40) {
        if (-not (Test-Path $folder)) { break }
        Start-Sleep -Milliseconds 500
    }
    Assert 'the folder is gone' (-not (Test-Path $folder))
    Assert 'the entry in Settings is gone' (-not (Test-Path $key))
    foreach ($link in $links) { Assert "no $link" (-not (Test-Path $link)) }
}

function Get-Hash($file) { (Get-FileHash $file).Hash }

$newer = & "$PSScriptRoot/build.ps1" -Exe $Exe -Out $work -Version '99.0.0' | Select-Object -Last 1

'--- install'
Assert 'it installs' ((Install $Setup) -eq 0)
Assert 'the program is the one that was built' ((Get-Hash "$usual/rs-taskmgr.exe") -eq (Get-Hash $Exe))
Assert 'Settings knows the version' ((Get-ItemProperty $key).DisplayVersion -eq $version)
Assert 'it is in the Start menu' (Test-Path $links[0])
Assert 'nothing is on the desktop' (-not (Test-Path $links[1]))
Assert 'others cannot change the program' (-not ((Get-Acl "$usual/rs-taskmgr.exe").Access |
    Where-Object { $_.IdentityReference -like '*\Users' -and $_.FileSystemRights -match 'Write|Modify|FullControl' }))

'--- while the program is open'
$app = Open-App $usual
Assert 'an update refuses' ((Install $newer) -ne 0)
Uninstall $usual
Assert 'the program is still there' (Test-Path "$usual/rs-taskmgr.exe")
Assert 'the program is still open' (-not $app.HasExited)
Assert 'the version is still the old one' ((Get-ItemProperty $key).DisplayVersion -eq $version)
Close-App $app

'--- update'
Assert 'it updates' ((Install $newer '/TASKS=desktopicon') -eq 0)
Assert 'Settings knows the new version' ((Get-ItemProperty $key).DisplayVersion -eq '99.0.0')
Assert 'it is on the desktop when asked for' (Test-Path $links[1])
Assert 'an older version refuses' ((Install $Setup) -ne 0)
Assert 'the newer version stays' ((Get-ItemProperty $key).DisplayVersion -eq '99.0.0')

'--- remove'
Uninstall $usual
Assert-Gone $usual

'--- a folder with Vietnamese letters'
$folder = "$work/Nguyễn Việt Tùng/rs-taskmgr"
Assert 'it installs' ((Install $Setup "/DIR=`"$folder`"") -eq 0)
Close-App (Open-App $folder)
Uninstall $folder
Assert-Gone $folder

'--- signing, with a certificate only this machine trusts'
$certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Test only' -CertStoreLocation Cert:\CurrentUser\My
Export-Certificate $certificate "$work/test.cer" | Out-Null
Import-Certificate "$work/test.cer" -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$signed = & "$PSScriptRoot/build.ps1" -Exe $Exe -Out "$work/signed" -Thumbprint $certificate.Thumbprint `
    -TimestampUrl 'http://timestamp.digicert.com' | Select-Object -Last 1
Assert 'it installs' ((Install $signed) -eq 0)
foreach ($file in $signed, "$usual/rs-taskmgr.exe", "$usual/unins000.exe") {
    $signature = Get-AuthenticodeSignature $file
    Assert "$file is signed" ($signature.Status -eq 'Valid')
    Assert "$file has a time" ($null -ne $signature.TimeStamperCertificate)
}
Uninstall $usual
Assert-Gone $usual
