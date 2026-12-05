# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
#
# Local HTTPS feed for the Windows ARM64 update test. Started by run.ps1 after
# the hosts entry and the certificate binding exist. It answers only:
#   /<repo>/releases/latest/download/latest.json   -> <Root>\latest.json
#   /<repo>/releases/download/<Tag>/<file>         -> <Root>\<file>
# Anything else is 404. Every request is appended to the log.
param(
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Log,
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$Repo
)
$ErrorActionPreference = 'Stop'
$base = "/$Repo/releases"
$listener = [System.Net.HttpListener]::new()
$listener.Prefixes.Add('https://github.com/')
$listener.Start()
Add-Content -Path $Log -Value 'READY'
while ($true) {
    $ctx = $listener.GetContext()
    $status = 500
    $path = ''
    try {
        $path = $ctx.Request.Url.AbsolutePath
        $file = $null
        if ($path -eq "$base/latest/download/latest.json") {
            $file = Join-Path $Root 'latest.json'
        } elseif ($path.StartsWith("$base/download/$Tag/")) {
            $name = [System.IO.Path]::GetFileName($path)
            if ($name -match '^[A-Za-z0-9._-]+$') { $file = Join-Path $Root $name }
        }
        if ($file -and (Test-Path -LiteralPath $file -PathType Leaf)) {
            $status = 200
            $ctx.Response.StatusCode = 200
            $ctx.Response.ContentType = if ($file.EndsWith('.json')) { 'application/json' } else { 'application/octet-stream' }
            $ctx.Response.ContentLength64 = (Get-Item -LiteralPath $file).Length
            if ($ctx.Request.HttpMethod -ne 'HEAD') {
                $fs = [System.IO.File]::OpenRead($file)
                try { $fs.CopyTo($ctx.Response.OutputStream) } finally { $fs.Dispose() }
            }
        } else {
            $status = 404
            $ctx.Response.StatusCode = 404
        }
    } catch {
        Add-Content -Path $Log -Value "ERROR $path $($_.Exception.Message)"
    } finally {
        try { $ctx.Response.Close() } catch { }
        Add-Content -Path $Log -Value ('{0} {1} {2} {3}' -f (Get-Date -Format 'HH:mm:ss'), $ctx.Request.HttpMethod, $path, $status)
    }
}
