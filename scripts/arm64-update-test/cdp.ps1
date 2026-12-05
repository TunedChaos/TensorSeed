# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
#
# Driving the running Desktop app over WebView2's remote debugging port (the
# DevTools protocol). run.ps1 dot-sources this and sets $DebugPort first.
# The app is started with
#   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>
# and the page then evaluates the app's own commands through the same
# window.__TAURI_INTERNALS__.invoke the Settings page uses.

function Wait-Until([scriptblock]$Condition, [int]$TimeoutSec, [int]$EverySec = 2) {
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    $lastError = $null
    while ((Get-Date) -lt $deadline) {
        try {
            $r = & $Condition
            if ($r) { return $r }
            $lastError = $null
        } catch {
            $lastError = $_.Exception.Message
        }
        Start-Sleep -Seconds $EverySec
    }
    if ($lastError) { throw "Timed out after ${TimeoutSec}s. Last error: $lastError" }
    return $null
}

function Get-PageSocket {
    try {
        $targets = Invoke-RestMethod -Uri "http://127.0.0.1:$DebugPort/json/list" -TimeoutSec 5
    } catch { return $null }
    $page = @($targets | Where-Object { $_.type -eq 'page' -and $_.webSocketDebuggerUrl }) | Select-Object -First 1
    if ($page) { return $page.webSocketDebuggerUrl }
    return $null
}

# One Runtime.evaluate over the DevTools protocol. Returns the result value
# (a string for everything this script asks for). Throws when the socket
# drops, which is expected when the app exits during an install.
function Invoke-Cdp([string]$SocketUrl, [string]$Expression, [bool]$Await = $true, [int]$TimeoutSec = 60) {
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $cts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds($TimeoutSec))
    try {
        [void]$ws.ConnectAsync([Uri]$SocketUrl, $cts.Token).GetAwaiter().GetResult()
        $msg = @{ id = 1; method = 'Runtime.evaluate'; params = @{
                expression = $Expression; awaitPromise = $Await; returnByValue = $true; userGesture = $true } } |
            ConvertTo-Json -Depth 6 -Compress
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($msg)
        [void]$ws.SendAsync([ArraySegment[byte]]::new($bytes), [System.Net.WebSockets.WebSocketMessageType]::Text, $true, $cts.Token).GetAwaiter().GetResult()
        $buf = [byte[]]::new(65536)
        while ($true) {
            $sb = [System.Text.StringBuilder]::new()
            do {
                $r = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), $cts.Token).GetAwaiter().GetResult()
                if ($r.MessageType -eq [System.Net.WebSockets.WebSocketMessageType]::Close) { throw 'DevTools socket closed.' }
                [void]$sb.Append([System.Text.Encoding]::UTF8.GetString($buf, 0, $r.Count))
            } until ($r.EndOfMessage)
            $o = $sb.ToString() | ConvertFrom-Json
            if ($o.PSObject.Properties['id'] -and $o.id -eq 1) {
                if ($o.PSObject.Properties['error']) { throw "DevTools error: $($o.error.message)" }
                if ($o.result.PSObject.Properties['exceptionDetails']) { throw "Page exception: $($o.result.exceptionDetails.text)" }
                return $o.result.result.value
            }
        }
    } finally {
        try {
            if ($ws.State -eq [System.Net.WebSockets.WebSocketState]::Open) {
                [void]$ws.CloseOutputAsync([System.Net.WebSockets.WebSocketCloseStatus]::NormalClosure, '', [System.Threading.CancellationToken]::None).GetAwaiter().GetResult()
            }
        } catch { }
        $ws.Dispose(); $cts.Dispose()
    }
}

# The app's own commands, as the Settings page calls them.
function Invoke-AppCommand([string]$SocketUrl, [string]$Command, [string]$ArgsJson = '{}') {
    $js = "(async () => { try { const v = await window.__TAURI_INTERNALS__.invoke('$Command', $ArgsJson); return JSON.stringify({ ok: true, value: v }); } catch (e) { return JSON.stringify({ ok: false, error: String(e) }); } })()"
    $raw = Invoke-Cdp $SocketUrl $js $true 90
    return ($raw | ConvertFrom-Json)
}

function Wait-AppReady([int]$TimeoutSec = 90) {
    $sock = Wait-Until -TimeoutSec $TimeoutSec -EverySec 3 -Condition {
        $s = Get-PageSocket
        if (-not $s) { return $null }
        try {
            $ready = Invoke-Cdp $s "document.readyState === 'complete' && typeof window.__TAURI_INTERNALS__ === 'object'" $false 15
            if ($ready -eq $true) { return $s }
        } catch { }
        return $null
    }
    if (-not $sock) {
        if (Get-Command Show-AppDiagnostics -ErrorAction SilentlyContinue) { Show-AppDiagnostics }
        throw 'The app window did not come up on the debug port.'
    }
    return $sock
}

# Start update_install without waiting: a successful Windows install ends the
# app, so the call may never return. Poll Get-InstallState for the outcome.
function Start-InstallCall([string]$SocketUrl, [string]$Version) {
    $js = "(() => { window.__tsErr = null; window.__tsDone = false; window.__TAURI_INTERNALS__.invoke('update_install', { version: '$Version' }).then(() => { window.__tsDone = true; }).catch((e) => { window.__tsErr = String(e); }); return 'started'; })()"
    [void](Invoke-Cdp $SocketUrl $js $false 30)
}

function Get-InstallCallState([string]$SocketUrl) {
    $raw = Invoke-Cdp $SocketUrl 'JSON.stringify({ err: window.__tsErr, done: window.__tsDone })' $false 15
    return ($raw | ConvertFrom-Json)
}
