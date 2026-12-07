#Requires -Version 7.0
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
#
# Windows ARM64 in-place update test for Tensorseed Desktop. Meant for the
# windows-11-arm GitHub runner (see .github/workflows/arm64-update-test.yml);
# it changes the machine (hosts file, trusted root, firewall-free local HTTPS
# binding, installed software), so do not run it on a machine you use.
#
# What it does
#   1. Downloads the old release's ARM64 installer from the public release and
#      checks it against that release's SHA256SUMS and minisign signature.
#   2. Installs it (NSIS per user, or MSI per machine) and checks the install.
#   3. Points github.com at a local HTTPS server on this machine (hosts entry,
#      throwaway CA trusted on this machine only) that serves latest.json and
#      the installers under the real GitHub paths. The installed app is
#      unmodified and asks the URL it always asks.
#   4. Drives the running app over WebView2's remote debugging port: it calls
#      the app's own update_check and update_install commands, the same ones
#      the Settings page calls.
#   5. Negative control: a feed carrying a wrong signature must be refused and
#      leave the install untouched.
#   6. Full mode only: the real signed feed must update the install in place to
#      the new version, keeping the install type and folder.
#
# Modes
#   dry   No signed files needed. Steps 1 to 5 against a synthetic feed. It
#         proves the harness (redirect, CA trust, local server, debug port) works
#         and that the app reaches the signature check.
#   full  Steps 1 to 6 with the real signed latest.json and the installers from
#         the release build.
#
# Nothing here reads or needs a signing key, a token, or a secret.
param(
    [Parameter(Mandatory)][ValidateSet('nsis', 'msi')][string]$Installer,
    [ValidateSet('dry', 'full')][string]$Mode = 'dry',
    [string]$OldVersion = '0.4.2',
    [string]$NewVersion = '0.4.3',
    [string]$Repo = 'TunedChaos/TensorSeed',
    [string]$Work = (Join-Path ($env:RUNNER_TEMP ?? $env:TEMP) 'update-test'),
    [string]$NewDir,
    [string]$LatestJsonFile,
    [string]$MinisignExe,
    [string]$PubKey = (Join-Path $PSScriptRoot '../../keys/tensorseed-release.pub'),
    [switch]$Cleanup
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'feed.ps1')
. (Join-Path $PSScriptRoot 'cdp.ps1')

$DebugPort = 9222
$ExeName = 'tensorseed-desktop.exe'
$ProcName = 'tensorseed-desktop'
$HostsPath = Join-Path $env:SystemRoot 'System32\drivers\etc\hosts'
$HostsMarker = '# tensorseed-update-test'
$CaSubject = 'CN=Tensorseed Update Test CA'
$SslAppId = '{6f1c3d3a-7a1e-4c8e-9a53-0b6a1d2f4e11}'
$Feed = Join-Path $Work 'feed'
$Logs = Join-Path $Work 'logs'
$ServerLog = Join-Path $Logs 'feed-server.log'
$ServerPidFile = Join-Path $Work 'server.pid'

$OldFile = if ($Installer -eq 'nsis') { "Tensorseed.Desktop_${OldVersion}_arm64-setup.exe" } else { "Tensorseed.Desktop_${OldVersion}_arm64_en-US.msi" }
$NewFile = if ($Installer -eq 'nsis') { "Tensorseed.Desktop_${NewVersion}_arm64-setup.exe" } else { "Tensorseed.Desktop_${NewVersion}_arm64_en-US.msi" }
$PlatformKey = "windows-aarch64-$Installer"
$OtherKey = if ($Installer -eq 'nsis') { 'windows-aarch64-msi' } else { 'windows-aarch64-nsis' }
$HiveExpected = if ($Installer -eq 'nsis') { 'HKEY_CURRENT_USER' } else { 'HKEY_LOCAL_MACHINE' }
$MarkerFile = Join-Path $env:APPDATA 'tensorseed\update-test-marker.txt'

function Write-Step([string]$Text) { Write-Host ("`n=== {0}" -f $Text) }

# ---------------------------------------------------------------- redirect

function Remove-Redirect {
    if (Test-Path $HostsPath) {
        $kept = @(Get-Content -Path $HostsPath | Where-Object { $_ -notlike "*$HostsMarker*" })
        Set-Content -Path $HostsPath -Value $kept
    }
    netsh http delete sslcert ipport=0.0.0.0:443 2>&1 | Out-Null
    foreach ($store in 'Cert:\LocalMachine\Root', 'Cert:\LocalMachine\My') {
        Get-ChildItem $store -ErrorAction SilentlyContinue |
            Where-Object { $_.Subject -eq $CaSubject -or ($_.Subject -eq 'CN=github.com' -and $_.Issuer -eq $CaSubject) } |
            Remove-Item -ErrorAction SilentlyContinue
    }
    ipconfig /flushdns 2>&1 | Out-Null
}

function Remove-DebugPortPolicy {
    Remove-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments' -Recurse -ErrorAction SilentlyContinue
}

function Enable-Redirect {
    Remove-Redirect
    $notAfter = (Get-Date).AddDays(2)
    $ca = New-SelfSignedCertificate -Subject $CaSubject -KeyUsage CertSign, CRLSign `
        -TextExtension @('2.5.29.19={critical}{text}CA=true') -KeyAlgorithm RSA -KeyLength 2048 `
        -HashAlgorithm SHA256 -NotAfter $notAfter -CertStoreLocation Cert:\LocalMachine\My
    $leaf = New-SelfSignedCertificate -Subject 'CN=github.com' -DnsName 'github.com' -Signer $ca `
        -KeyAlgorithm RSA -KeyLength 2048 -HashAlgorithm SHA256 -NotAfter $notAfter `
        -CertStoreLocation Cert:\LocalMachine\My
    $caFile = Join-Path $Work 'test-ca.cer'
    Export-Certificate -Cert $ca -FilePath $caFile | Out-Null
    Import-Certificate -FilePath $caFile -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Remove-Item -Path "Cert:\LocalMachine\My\$($ca.Thumbprint)"   # the CA key is not needed any more
    netsh http add sslcert ipport=0.0.0.0:443 certhash=$($leaf.Thumbprint) appid=$SslAppId disablehttp2=enable |
        ForEach-Object { Write-Host "netsh: $_" }
    if ($LASTEXITCODE -ne 0) { throw 'netsh http add sslcert failed' }
    Add-Content -Path $HostsPath -Value "127.0.0.1 github.com $HostsMarker"
    Add-Content -Path $HostsPath -Value "::1 github.com $HostsMarker"
    ipconfig /flushdns 2>&1 | Out-Null
}

function Start-FeedServer {
    New-Item -ItemType Directory -Force -Path $Logs | Out-Null
    Remove-Item -Path $ServerLog -ErrorAction SilentlyContinue
    $pwsh = (Get-Process -Id $PID).Path
    $server = Join-Path $PSScriptRoot 'feed-server.ps1'
    $p = Start-Process -FilePath $pwsh -PassThru -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-File', $server, '-Root', $Feed, '-Log', $ServerLog, '-Tag', "v$NewVersion", '-Repo', $Repo)
    Set-Content -Path $ServerPidFile -Value $p.Id
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline) {
        if ((Test-Path $ServerLog) -and (Select-String -Path $ServerLog -Pattern '^READY' -Quiet)) { return }
        if ($p.HasExited) { throw "The feed server exited early (code $($p.ExitCode))." }
        Start-Sleep -Milliseconds 500
    }
    throw 'The feed server did not become ready.'
}

function Stop-FeedServer {
    if (Test-Path $ServerPidFile) {
        $id = [int](Get-Content $ServerPidFile)
        Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
        Remove-Item $ServerPidFile -ErrorAction SilentlyContinue
    }
}

# ---------------------------------------------------------------- install facts

function Get-TsInstall {
    $keys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
    $found = @(Get-ItemProperty $keys -ErrorAction SilentlyContinue |
        Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -like 'Tensorseed Desktop*' })
    foreach ($e in $found) {
        $hive = (($e.PSPath -replace '^.*Registry::', '') -split '\\')[0]
        $loc = if ($e.PSObject.Properties['InstallLocation']) { $e.InstallLocation } else { $null }
        if (-not $loc) {
            $loc = @("$env:LOCALAPPDATA\Tensorseed Desktop", "$env:ProgramFiles\Tensorseed Desktop") |
                Where-Object { Test-Path (Join-Path $_ $ExeName) } | Select-Object -First 1
        }
        $loc = if ($loc) { $loc.Trim('"').TrimEnd('\') } else { $null }
        $exe = if ($loc) { Join-Path $loc $ExeName } else { $null }
        $machine = 'n/a'; $productVersion = 'n/a'
        if ($exe -and (Test-Path $exe)) {
            # The in-place updater may still have this file open. Share the
            # read, retry a locked file, and leave n/a if it stays locked so
            # Wait-Until can poll again. Final checks still require AA64.
            $share = [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
            foreach ($attempt in 1..3) {
                try {
                    $fs = [System.IO.File]::Open($exe, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, $share)
                    try {
                        $b = [byte[]]::new($fs.Length)
                        $n = $fs.Read($b, 0, $b.Length)
                        if ($n -ge 0x40) {
                            $pe = [BitConverter]::ToInt32($b, 0x3C)
                            if ($pe -ge 0x40 -and ($pe + 6) -le $n) {
                                $machine = '{0:X4}' -f [BitConverter]::ToUInt16($b, $pe + 4)   # AA64 = ARM64
                                $productVersion = (Get-Item $exe).VersionInfo.ProductVersion
                            }
                        }
                    } finally { $fs.Dispose() }
                    break
                } catch [System.IO.IOException] {
                    if ($attempt -eq 3) { break }
                    Start-Sleep -Milliseconds 200
                }
            }
        }
        [pscustomobject]@{
            Hive = $hive; Name = $e.DisplayName; Version = ([string]$e.DisplayVersion -replace '^(\d+\.\d+\.\d+)\.0$', '$1')   # MSI reports a four part version
            Folder = $loc; Exe = $exe; ExeMachine = $machine; ExeVersion = $productVersion
        }
    }
}

function Get-InstallDirValue {
    foreach ($k in 'HKCU:\Software\Tuned Chaos\Tensorseed Desktop', 'HKLM:\Software\Tuned Chaos\Tensorseed Desktop') {
        if (Test-Path $k) { return [pscustomobject]@{ Key = $k; Value = [string](Get-Item $k).GetValue('') } }
    }
    return $null
}

# ---------------------------------------------------------------- driving the app

function Start-App([string]$Exe) {
    # Start the process directly (no shell) with the variable set in its own
    # environment, so WebView2 inside the app sees it.
    $psi = [System.Diagnostics.ProcessStartInfo]::new($Exe)
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = Split-Path $Exe
    $psi.Environment['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = "--remote-debugging-port=$DebugPort"
    # Tauri passes its own browser arguments to WebView2, which win over the
    # environment variable, so also use the documented WebView2 policy key
    # for additional browser arguments, scoped to this executable name.
    $key = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
    New-Item -Path $key -Force | Out-Null
    New-ItemProperty -Path $key -Name (Split-Path $Exe -Leaf) -Value "--remote-debugging-port=$DebugPort" -PropertyType String -Force | Out-Null
    Write-Host "Launching $Exe"
    [void][System.Diagnostics.Process]::Start($psi)
}

function Stop-App {
    Get-Process -Name $ProcName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}

# What to look at when the app does not come up on the debug port.
function Short([string]$s, [int]$n) { $s = ($s -replace '\s+', ' '); if ($s.Length -gt $n) { $s.Substring(0, $n) } else { $s } }

function Show-AppDiagnostics {
  try {
    Write-Host "`n--- app diagnostics ---"
    foreach ($n in $ProcName, 'msedgewebview2') {
        $ps = @(Get-Process -Name $n -ErrorAction SilentlyContinue)
        Write-Host ("{0}: {1} process(es)" -f $n, $ps.Count)
    }
    $procs = @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe' OR Name = '$ProcName.exe'" -ErrorAction SilentlyContinue)
    foreach ($pr in $procs) {
        $cl = [string]$pr.CommandLine
        if ($pr.Name -like "$ProcName*" -or $cl -match 'tensorseed|remote-debugging') {
            Write-Host ("  pid {0} {1}: {2}" -f $pr.ProcessId, $pr.Name, (Short $cl 700))
        }
    }
    Write-Host ("  webview processes total: {0}; with remote-debugging-port: {1}" -f @($procs | Where-Object { $_.Name -like 'msedgewebview2*' }).Count, @($procs | Where-Object { [string]$_.CommandLine -match 'remote-debugging-port' }).Count)
    Write-Host ("  env in this shell: WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS={0}" -f $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS)
    $appPids = @($procs | ForEach-Object { $_.ProcessId })
    Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $appPids -contains $_.OwningProcess -or $_.LocalPort -eq $DebugPort } |
        ForEach-Object { Write-Host ("  listening {0}:{1} pid {2}" -f $_.LocalAddress, $_.LocalPort, $_.OwningProcess) }
    foreach ($k in 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}') {
        if (Test-Path $k) { Write-Host ("WebView2 runtime {0}: {1}" -f $k, (Get-ItemProperty $k).pv) }
    }
    $ud = Join-Path $env:LOCALAPPDATA 'dev.tensorseed.desktop'
    Write-Host ("webview data folder exists: {0}" -f (Test-Path $ud))
    Get-ChildItem -Path $ud -Recurse -Filter 'DevToolsActivePort' -ErrorAction SilentlyContinue | ForEach-Object { Write-Host ("  {0}: {1}" -f $_.FullName, ((Get-Content $_.FullName) -join ' ')) }
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = (Get-Date).AddMinutes(-15) } -MaxEvents 40 -ErrorAction SilentlyContinue |
        Where-Object { $_.ProviderName -match 'Application Error|\.NET|Windows Error Reporting|Application Hang|WebView|Edge' } | Select-Object -First 8 |
        ForEach-Object { Write-Host ("  event {0} {1}: {2}" -f $_.Id, $_.ProviderName, (Short $_.Message 260)) }
    Write-Host '--- end diagnostics ---'
  } catch { Write-Host "diagnostics failed: $($_.Exception.Message)" }
}

# What to look at when an installer reports success but no install shows up.
function Show-InstallDiagnostics([string]$MsiLog) {
  try {
    Write-Host "`n--- install diagnostics ---"
    $roots = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    foreach ($r in $roots) {
        Get-ChildItem $r -ErrorAction SilentlyContinue | ForEach-Object {
            $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
            $dn = if ($p.PSObject.Properties['DisplayName']) { [string]$p.DisplayName } else { '' }
            if ($dn -match 'ensor|Tuned') { Write-Host ("  {0}: '{1}' {2}" -f $_.Name, $dn, $p.DisplayVersion) }
        }
    }
    foreach ($d in "$env:ProgramFiles\Tensorseed Desktop", "$env:LOCALAPPDATA\Tensorseed Desktop", "${env:ProgramFiles(x86)}\Tensorseed Desktop") {
        Write-Host ("  folder {0}: {1}" -f $d, (Test-Path $d))
    }
    if ($MsiLog -and (Test-Path $MsiLog)) {
        Write-Host "  msi log (selected lines):"
        Select-String -Path $MsiLog -Pattern 'Return value 3|Product: |Installation (success|failed|operation)|Installing product|ALLUSERS|MSIINSTALLPERUSER|APPLICATIONFOLDER|INSTALLDIR|Error [0-9]+|Note: 1: ' |
            Select-Object -First 25 | ForEach-Object { Write-Host ("    " + (Short $_.Line 300)) }
    }
    Write-Host '--- end diagnostics ---'
  } catch { Write-Host "install diagnostics failed: $($_.Exception.Message)" }
}

# ---------------------------------------------------------------- results

$script:Results = [System.Collections.Generic.List[object]]::new()
function Check([bool]$Ok, [string]$Name, [string]$Detail = '') {
    $script:Results.Add([pscustomobject]@{ Ok = $Ok; Name = $Name; Detail = $Detail })
    $tag = if ($Ok) { 'PASS' } else { 'FAIL' }
    Write-Host ("[{0}] {1}{2}" -f $tag, $Name, $(if ($Detail) { " ($Detail)" } else { '' }))
}

function Write-Summary {
    $failed = @($script:Results | Where-Object { -not $_.Ok }).Count
    $lines = @("### ARM64 update test: $Installer, $Mode mode, $OldVersion to $NewVersion", '',
        '| Result | Check | Detail |', '|---|---|---|')
    foreach ($r in $script:Results) {
        $d = ([string]$r.Detail) -replace '\|', '/' -replace "[\r\n]+", ' '
        $lines += ('| {0} | {1} | {2} |' -f $(if ($r.Ok) { 'pass' } else { 'FAIL' }), $r.Name, $d)
    }
    $lines += ''
    $lines += $(if ($failed) { "**$failed check(s) failed.**" } else { '**All checks passed.**' })
    $text = $lines -join "`n"
    if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $text }
    Write-Host "`n$text"
    return $failed
}

# ---------------------------------------------------------------- main

if ($Cleanup) {
    Stop-FeedServer
    Stop-App
    Remove-Redirect
    Remove-DebugPortPolicy
    Write-Host 'Redirect, certificates, binding, and server removed.'
    return
}

New-Item -ItemType Directory -Force -Path $Work, $Feed, $Logs | Out-Null
$exitCode = 1
try {
    Write-Step "Prerequisites ($Installer, $Mode)"
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    Check $isAdmin 'running elevated'
    $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    Check ($arch -eq 'Arm64') 'OS architecture is Arm64' $arch
    Check (Test-Path $MinisignExe) 'minisign is available' $MinisignExe
    if (-not $isAdmin -or $arch -ne 'Arm64' -or -not (Test-Path $MinisignExe)) { throw 'Prerequisites failed.' }

    Write-Step "Download and verify the $OldVersion installer"
    $old = Join-Path $Work 'old'
    New-Item -ItemType Directory -Force -Path $old | Out-Null
    gh release download "v$OldVersion" --repo $Repo --dir $old --clobber `
        --pattern $OldFile --pattern SHA256SUMS --pattern SHA256SUMS.minisig --pattern latest.json
    if ($LASTEXITCODE -ne 0) { throw "gh release download failed ($LASTEXITCODE)" }
    $sumsOut = & $MinisignExe -V -p $PubKey -m (Join-Path $old 'SHA256SUMS') 2>&1
    $sumsOut | ForEach-Object { Write-Host "minisign: $_" }
    Check ($LASTEXITCODE -eq 0) "v$OldVersion SHA256SUMS minisign signature verifies"
    $keyId = ((Get-Content $PubKey -TotalCount 1) -split ' ')[-1]
    Check ($keyId -eq 'F5D2D3C4C27D459D') 'release public key id is F5D2D3C4C27D459D' $keyId
    $line = Get-Content (Join-Path $old 'SHA256SUMS') | Where-Object { $_ -match [regex]::Escape($OldFile) + '$' } | Select-Object -First 1
    $wantHash = if ($line) { ($line -split '\s+')[0].ToLowerInvariant() } else { '' }
    $gotHash = (Get-FileHash (Join-Path $old $OldFile) -Algorithm SHA256).Hash.ToLowerInvariant()
    Check ($wantHash -and $wantHash -eq $gotHash) "$OldFile matches the signed SHA256SUMS" $gotHash
    if (-not ($wantHash -and $wantHash -eq $gotHash)) { throw 'Old installer failed verification.' }
    $oldFeed = Get-Content (Join-Path $old 'latest.json') -Raw | ConvertFrom-Json

    Write-Step 'Prepare the feeds'
    $feedGood = $null
    if ($Mode -eq 'dry') {
        $dummy = "dryrun-$Installer.bin"
        [System.IO.File]::WriteAllBytes((Join-Path $Feed $dummy), [byte[]](@(1..255) * 16))
        $feedBad = New-DryFeed -OldFeed $oldFeed -Repo $Repo -NewVersion $NewVersion -PlatformKey $PlatformKey -FileName $dummy
        $expectFile = $dummy
    } else {
        Check (Test-Path $LatestJsonFile) 'signed latest.json was provided'
        Check (Test-Path (Join-Path $NewDir $NewFile)) "$NewFile was downloaded from the release build run"
        $feedGood = Get-Content $LatestJsonFile -Raw
        $problems = Test-SignedFeed -LatestJson $feedGood -Repo $Repo -NewVersion $NewVersion -PlatformKey $PlatformKey -FileName $NewFile
        Check ($problems.Count -eq 0) 'latest.json matches this test' ($problems -join '; ')
        if ($problems.Count -ne 0) { throw 'latest.json is not usable.' }
        Copy-Item (Join-Path $NewDir $NewFile) (Join-Path $Feed $NewFile) -Force
        $newHash = (Get-FileHash (Join-Path $Feed $NewFile) -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Host "sha256 of $NewFile under test: $newHash"
        if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value "sha256 of ``$NewFile`` under test: ``$newHash``" }
        $feedBad = New-TamperedFeed -LatestJson $feedGood -PlatformKey $PlatformKey -OtherKey $OtherKey
        $expectFile = $NewFile
    }

    Write-Step "Install $OldVersion ($Installer)"
    $oldPath = Join-Path $old $OldFile
    $msiLog = $null
    if ($Installer -eq 'nsis') {
        $p = Start-Process -FilePath $oldPath -ArgumentList '/S' -Wait -PassThru
    } else {
        $msiLog = Join-Path $Logs 'msi-install-old.log'
        $p = Start-Process -FilePath 'msiexec.exe' -Wait -PassThru -ArgumentList @('/i', "`"$oldPath`"", '/qn', '/norestart', '/L*v', "`"$msiLog`"")
    }
    Check (@(0, 3010) -contains $p.ExitCode) "$OldVersion installer exit code" "$($p.ExitCode)"
    $inst = Wait-Until -TimeoutSec 90 -Condition { @(Get-TsInstall | Where-Object { $_.Version -eq $OldVersion })[0] }
    Check ([bool]$inst) "uninstall entry shows $OldVersion"
    if (-not $inst) { Show-InstallDiagnostics $msiLog; throw 'The old version did not install.' }
    $all = @(Get-TsInstall)
    Check ($all.Count -eq 1) 'exactly one uninstall entry' "$($all.Count)"
    Check ($inst.Hive -eq $HiveExpected) "install type is $HiveExpected" $inst.Hive
    Check ($inst.ExeMachine -eq 'AA64') 'installed executable is ARM64 (AA64)' $inst.ExeMachine
    Check ($inst.ExeVersion -like "$OldVersion*") "executable product version is $OldVersion" $inst.ExeVersion
    Check ([bool]$inst.Folder -and (Test-Path $inst.Exe)) 'install folder and executable exist' $inst.Folder
    $dirValue = Get-InstallDirValue
    Write-Host ("install-folder registry value: {0}" -f $(if ($dirValue) { "$($dirValue.Key) = '$($dirValue.Value)'" } else { 'absent' }))
    if ($Installer -eq 'nsis') {
        Check ($dirValue -and $dirValue.Key -like 'HKCU*' -and $dirValue.Value.TrimEnd('\') -eq $inst.Folder) 'per-user install folder is recorded under HKCU\Software\Tuned Chaos'
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $MarkerFile) | Out-Null
    Set-Content -Path $MarkerFile -Value 'update test marker'
    $folder0 = $inst.Folder; $hive0 = $inst.Hive

    Write-Step 'Redirect github.com to the local feed'
    Enable-Redirect
    Set-Content -Path (Join-Path $Feed 'latest.json') -Value $feedBad -NoNewline
    Start-FeedServer
    $probe = Invoke-WebRequest -Uri "https://github.com/$Repo/releases/latest/download/latest.json" -UseBasicParsing
    Check ($probe.StatusCode -eq 200) 'local feed answers on the github.com URL (system trust)' "$($probe.StatusCode)"

    Write-Step 'Negative control: the app must refuse a feed with a wrong signature'
    Start-App $inst.Exe
    $sock = Wait-AppReady
    $info = Invoke-AppCommand $sock 'update_info'
    Check ($info.ok -and $info.value.currentVersion -eq $OldVersion) "app reports version $OldVersion" "$($info | ConvertTo-Json -Compress -Depth 5)"
    Check ($info.ok -and $info.value.channel -eq $Installer) "app reports channel $Installer" "$($info.value.channel)"
    Check ($info.ok -and $info.value.selfUpdates -eq $true) 'app says this build updates itself'
    $chk = Invoke-AppCommand $sock 'update_check'
    Check ($chk.ok -and $chk.value -and $chk.value.version -eq $NewVersion) "update_check offers $NewVersion" "$($chk | ConvertTo-Json -Compress -Depth 5)"
    Start-InstallCall $sock $NewVersion
    $state = Wait-Until -TimeoutSec 180 -EverySec 3 -Condition { try { $s = Get-InstallCallState $sock; if ($s.err -or $s.done) { $s } } catch { $null } }
    Check ([bool]$state -and [bool]$state.err -and -not $state.done) 'update_install is refused' "$($state.err)"
    $reqLog = Get-Content $ServerLog -Raw
    Check ($reqLog -match "GET /$([regex]::Escape($Repo))/releases/latest/download/latest.json 200") 'server saw the latest.json request'
    Check ($reqLog -match "GET /$([regex]::Escape($Repo))/releases/download/v$([regex]::Escape($NewVersion))/$([regex]::Escape($expectFile)) 200") 'server saw the download request (the app reached the signature check)' $expectFile
    Check ([bool](Get-Process -Name $ProcName -ErrorAction SilentlyContinue)) 'app is still running after the refusal'
    $after = @(Get-TsInstall)
    Check ($after.Count -eq 1 -and $after[0].Version -eq $OldVersion -and $after[0].Folder -eq $folder0) "install is untouched after the refusal ($OldVersion, same folder)"

    if ($Mode -eq 'full') {
        Write-Step "Update $OldVersion to $NewVersion with the signed feed"
        Set-Content -Path (Join-Path $Feed 'latest.json') -Value $feedGood -NoNewline
        $chk = Invoke-AppCommand $sock 'update_check'
        Check ($chk.ok -and $chk.value -and $chk.value.version -eq $NewVersion) "update_check offers $NewVersion (signed feed)" "$($chk | ConvertTo-Json -Compress -Depth 5)"
        Start-InstallCall $sock $NewVersion
        $gone = Wait-Until -TimeoutSec 180 -EverySec 2 -Condition { -not (Get-Process -Name $ProcName -ErrorAction SilentlyContinue) }
        $callState = $null
        if (-not $gone) { try { $callState = Get-InstallCallState $sock } catch { } }
        Check ([bool]$gone) 'app exits so the installer can run' "$($callState | ConvertTo-Json -Compress)"
        $upd = Wait-Until -TimeoutSec 300 -EverySec 3 -Condition { @(Get-TsInstall | Where-Object { $_.Version -eq $NewVersion })[0] }
        Check ([bool]$upd) "uninstall entry shows $NewVersion"
        [void](Wait-Until -TimeoutSec 90 -EverySec 3 -Condition { -not (Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like '*setup*' }) })
        Start-Sleep -Seconds 15
        $relaunched = [bool](Get-Process -Name $ProcName -ErrorAction SilentlyContinue)
        Write-Host "app relaunched by the installer: $relaunched"
        if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value "App relaunched by the installer: **$relaunched** (informational)" }
        $inst2 = @(Get-TsInstall)
        Check ($inst2.Count -eq 1) 'exactly one uninstall entry after the update' "$($inst2.Count)"
        $i2 = $inst2 | Select-Object -First 1
        Check ($i2.Version -eq $NewVersion) "DisplayVersion is $NewVersion" $i2.Version
        Check ($i2.ExeVersion -like "$NewVersion*") "executable product version is $NewVersion" $i2.ExeVersion
        Check ($i2.ExeMachine -eq 'AA64') 'updated executable is ARM64 (AA64)' $i2.ExeMachine
        Check ($i2.Hive -eq $hive0) 'install type is unchanged' "$hive0 -> $($i2.Hive)"
        Check ($i2.Folder -eq $folder0) 'install folder is unchanged' "$folder0 -> $($i2.Folder)"
        Check (Test-Path $MarkerFile) 'user data folder is untouched'
        $dir2 = Get-InstallDirValue
        if ($Installer -eq 'nsis') {
            Check ($dir2 -and $dir2.Key -like 'HKCU*' -and $dir2.Value.TrimEnd('\') -eq $i2.Folder) 'per-user install folder is still recorded under HKCU\Software\Tuned Chaos'
        }
        if (-not $relaunched) { Start-App $i2.Exe }
        $sock2 = Wait-AppReady
        $info2 = Invoke-AppCommand $sock2 'update_info'
        Check ($info2.ok -and $info2.value.currentVersion -eq $NewVersion) "app reports version $NewVersion" "$($info2 | ConvertTo-Json -Compress -Depth 5)"
        Check ($info2.ok -and $info2.value.channel -eq $Installer) "app still reports channel $Installer" "$($info2.value.channel)"
        $chk2 = Invoke-AppCommand $sock2 'update_check'
        Check ($chk2.ok -and -not $chk2.value) 'no further update is offered' "$($chk2 | ConvertTo-Json -Compress -Depth 5)"
    }
    $exitCode = 0
} catch {
    Check $false 'harness error' ($_.Exception.Message + ' @ ' + $_.ScriptStackTrace.Split("`n")[0])
    Write-Host ($_ | Out-String)
} finally {
    Write-Step 'Clean up'
    Stop-App
    Stop-FeedServer
    Remove-Redirect
    Get-ChildItem $Logs -ErrorAction SilentlyContinue | Out-Null
}
$failed = Write-Summary
if ($failed -gt 0 -or $exitCode -ne 0) { exit 1 }
