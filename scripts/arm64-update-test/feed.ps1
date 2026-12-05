# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
#
# Feed helpers for the Windows ARM64 update test (run.ps1 dot-sources this).
# Pure functions: no network, no registry, no system changes.

function Get-FeedEntry {
    param([Parameter(Mandatory)]$Feed, [Parameter(Mandatory)][string]$Key)
    $p = $Feed.platforms.PSObject.Properties[$Key]
    if ($p) { return $p.Value }
    return $null
}

# A feed that announces $NewVersion for one Windows ARM64 platform key, with a
# well-formed signature that does NOT match the file it points at. The
# signature is borrowed from the published feed of the old release. A client
# that works accepts the announcement, fetches the file, and rejects it at the
# signature check. Used by dry mode, and it shows the whole path up to that
# check works.
function New-DryFeed {
    param(
        [Parameter(Mandatory)]$OldFeed,
        [Parameter(Mandatory)][string]$Repo,
        [Parameter(Mandatory)][string]$NewVersion,
        [Parameter(Mandatory)][string]$PlatformKey,
        [Parameter(Mandatory)][string]$FileName
    )
    $sig = $null
    foreach ($p in $OldFeed.platforms.PSObject.Properties) {
        if ($p.Value.signature) { $sig = $p.Value.signature; break }
    }
    if (-not $sig) { throw 'The old feed has no signature to borrow.' }
    $feed = [ordered]@{
        version  = $NewVersion
        notes    = 'Harness check. Not a real release.'
        pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
        platforms = [ordered]@{
            $PlatformKey = [ordered]@{
                signature = $sig
                url       = "https://github.com/$Repo/releases/download/v$NewVersion/$FileName"
            }
        }
    }
    return ($feed | ConvertTo-Json -Depth 6)
}

# The same feed text with the signatures of two platform keys swapped, so the
# entry for $PlatformKey carries a well-formed signature for a different file.
# A client must refuse it. The text is edited in place (not parsed and written
# back) so nothing else in the file changes.
function New-TamperedFeed {
    param(
        [Parameter(Mandatory)][string]$LatestJson,
        [Parameter(Mandatory)][string]$PlatformKey,
        [Parameter(Mandatory)][string]$OtherKey
    )
    $feed = $LatestJson | ConvertFrom-Json
    $a = Get-FeedEntry $feed $PlatformKey
    $b = Get-FeedEntry $feed $OtherKey
    if (-not $a -or -not $b) { throw "latest.json needs both $PlatformKey and $OtherKey." }
    $sa = $a.signature
    $sb = $b.signature
    if (-not $sa -or -not $sb -or $sa -eq $sb) { throw 'Need two different non-empty signatures to tamper.' }
    foreach ($s in $sa, $sb) {
        $n = ([regex]::Matches($LatestJson, [regex]::Escape('"' + $s + '"'))).Count
        if ($n -ne 1) { throw "A signature appears $n times in the feed text; expected exactly once." }
    }
    $ph = '"@@SWAP@@"'
    return $LatestJson.Replace('"' + $sa + '"', $ph).Replace('"' + $sb + '"', '"' + $sa + '"').Replace($ph, '"' + $sb + '"')
}

# Problems with a signed latest.json for this test, as a list of strings.
# An empty list means the file is usable.
function Test-SignedFeed {
    param(
        [Parameter(Mandatory)][string]$LatestJson,
        [Parameter(Mandatory)][string]$Repo,
        [Parameter(Mandatory)][string]$NewVersion,
        [Parameter(Mandatory)][string]$PlatformKey,
        [Parameter(Mandatory)][string]$FileName
    )
    $problems = @()
    try { $feed = $LatestJson | ConvertFrom-Json } catch { return @("latest.json is not valid JSON: $($_.Exception.Message)") }
    if ($feed.version -ne $NewVersion) { $problems += "version is '$($feed.version)', expected '$NewVersion'" }
    $e = Get-FeedEntry $feed $PlatformKey
    if (-not $e) { return $problems + "no entry for $PlatformKey" }
    if (-not $e.signature) { $problems += "$PlatformKey has an empty signature" }
    $want = "https://github.com/$Repo/releases/download/v$NewVersion/$FileName"
    if ($e.url -ne $want) { $problems += "$PlatformKey url is '$($e.url)', expected '$want'" }
    return $problems
}
