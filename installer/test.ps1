# Installs, updates and removes the program for real, so it is meant for the build machine on GitHub.
# With -OnThisPc, somebody has agreed to it on their own PC. Run it as an administrator there. It
# leaves out signing, which would make the PC trust one more certificate.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Notices, [switch]$OnThisPc)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -and -not $OnThisPc) { throw 'This changes what is installed. See -OnThisPc.' }

$key = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{B1D94A37-7C0D-4E8B-8F26-0A6C95E3D214}_is1'
$usual = "$env:ProgramFiles/rs-taskmgr"
$links = @((Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'rs-taskmgr.lnk'), (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'rs-taskmgr.lnk'))
$work = Join-Path ([IO.Path]::GetTempPath()) "rs-taskmgr-test-$PID"
$version = (Get-Item $Exe).VersionInfo.ProductVersion

function Assert($what, $holds) {
    if (-not $holds) { throw "wrong: $what" }
    "ok: $what"
}

# Silent, and nothing more: a question would wait for ever.
function Invoke-Silent($file, $more) {
    $process = Start-Process $file (@('/VERYSILENT', '/NORESTART') + $more) -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(120000)) { $process.Kill(); throw "$file waits for somebody" }
    $process.ExitCode
}

function Install($file, $more = @()) { Invoke-Silent $file $more }

function Uninstall($folder) { Invoke-Silent "$folder/unins000.exe" @() }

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

foreach ($there in @($key, $usual) + $links) {
    if (Test-Path $there) { throw "$there is there already, and this would remove it" }
}
$newer = & "$PSScriptRoot/build.ps1" -Exe $Exe -Notices $Notices -Out $work -Version '99.0.0' | Select-Object -Last 1

'--- install'
Assert 'it installs' ((Install $Setup) -eq 0)
Assert 'the program is the one that was built' ((Get-Hash "$usual/rs-taskmgr.exe") -eq (Get-Hash $Exe))
Assert 'the licences are there' (Test-Path "$usual/THIRD-PARTY-NOTICES.html")
Assert 'Settings knows the version' ((Get-ItemProperty $key).DisplayVersion -eq $version)
Assert 'it is in the Start menu' (Test-Path $links[0])
Assert 'nothing is on the desktop' (-not (Test-Path $links[1]))
# SYSTEM, Administrators, TrustedInstaller, and whoever made the file, who was one of them.
$trusted = 'S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464', 'S-1-3-0'
foreach ($path in $usual, "$usual/rs-taskmgr.exe") {
    $sid = [Security.Principal.SecurityIdentifier]
    # Write, Delete, DeleteSubdirectoriesAndFiles, ChangePermissions, TakeOwnership, and the generic forms.
    $changes = 0x116 -bor 0x10000 -bor 0x40 -bor 0x40000 -bor 0x80000 -bor 0x50000000
    $others = (Get-Acl $path).GetAccessRules($true, $true, $sid) | Where-Object {
        $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -notin $trusted -and
        ([int]$_.FileSystemRights -band $changes)
    }
    $others
    Assert "only administrators can change $path" (-not $others)
}

'--- while the program is open'
$app = Open-App $usual
Assert 'an update refuses' ((Install $newer) -eq 1)
Assert 'the removal refuses' ((Uninstall $usual) -ne 0)
Assert 'the program is still there' (Test-Path "$usual/rs-taskmgr.exe")
Assert 'the program is still open' (-not $app.HasExited)
Assert 'the version is still the old one' ((Get-ItemProperty $key).DisplayVersion -eq $version)
Close-App $app

'--- update'
Assert 'it updates' ((Install $newer '/TASKS=desktopicon') -eq 0)
Assert 'Settings knows the new version' ((Get-ItemProperty $key).DisplayVersion -eq '99.0.0')
Assert 'it is on the desktop when asked for' (Test-Path $links[1])
Assert 'an older version refuses' ((Install $Setup) -eq 1)
Assert 'a second folder is refused' ((Install $newer "/DIR=`"$work/other`"") -eq 1)
Assert 'the newer version stays' ((Get-ItemProperty $key).DisplayVersion -eq '99.0.0')

'--- remove'
Assert 'it removes' ((Uninstall $usual) -eq 0)
Assert-Gone $usual

'--- a folder with Vietnamese letters'
$folder = "$work/Nguyễn Việt Tùng/rs-taskmgr"
Assert 'it installs' ((Install $Setup "/DIR=`"$folder`"") -eq 0)
Close-App (Open-App $folder)
Assert 'it removes' ((Uninstall $folder) -eq 0)
Assert-Gone $folder

if ($OnThisPc) { Remove-Item -Recurse -Force $work; return }

'--- signing, with a certificate only this machine trusts'
$certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Test only' -CertStoreLocation Cert:\CurrentUser\My
Export-Certificate -Cert $certificate -FilePath "$work/test.cer" | Out-Null
Import-Certificate -FilePath "$work/test.cer" -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$signed = & "$PSScriptRoot/build.ps1" -Exe $Exe -Notices $Notices -Out "$work/signed" -Thumbprint $certificate.Thumbprint `
    -TimestampUrl 'http://timestamp.digicert.com' | Select-Object -Last 1
Assert 'it installs' ((Install $signed) -eq 0)
foreach ($file in $signed, "$usual/rs-taskmgr.exe", "$usual/unins000.exe") {
    $signature = Get-AuthenticodeSignature $file
    Assert "$file is signed" ($signature.Status -eq 'Valid')
    Assert "$file has a time" ($null -ne $signature.TimeStamperCertificate)
}
Assert 'it removes' ((Uninstall $usual) -eq 0)
Assert-Gone $usual
