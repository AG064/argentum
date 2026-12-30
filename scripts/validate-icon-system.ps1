# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064

# The icons are Lucide drawings with one line width. Each is recorded with its hash, and
# each is used: what neither app draws does not stay.

[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$iconRoot = Join-Path $workspaceRoot "crates/argentum-desktop/assets/icons"
$catalog = [System.IO.File]::ReadAllText((Join-Path $iconRoot "catalog.json")) | ConvertFrom-Json -AsHashtable
$failures = [System.Collections.Generic.List[string]]::new()

if ($catalog.schema_version -ne 1) { $failures.Add("Icon catalog schema_version must be 1") }
if ($catalog.source.name -ne "Lucide") { $failures.Add("Icon catalog source must be Lucide") }
if ($catalog.source.license -ne "ISC AND MIT") { $failures.Add("Icon catalog must record the Lucide license") }
if (-not (Test-Path -LiteralPath (Join-Path $iconRoot "LICENSE") -PathType Leaf)) {
    $failures.Add("The Lucide license text is missing beside the icons")
}

$recorded = $catalog.icons
$files = @(Get-ChildItem -LiteralPath $iconRoot -Filter "*.svg" -File)
foreach ($file in $files) {
    $name = $file.BaseName
    if (-not $recorded.Contains($name)) {
        $failures.Add("Icon '$name' is not in the catalog")
        continue
    }
    # Line ends differ between working copies and say nothing about the drawing.
    $svg = [System.IO.File]::ReadAllText($file.FullName).Replace("`r`n", "`n")
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($svg)
    $hash = [System.Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
    if ($hash -ne $recorded[$name]) {
        $failures.Add("Icon '$name' does not match its recorded SHA-256")
    }
    if ($svg -notmatch 'viewBox="0 0 24 24"') {
        $failures.Add("Icon '$name' must use the 24 px Lucide viewBox")
    }
    if ($svg -notmatch 'stroke-width="1\.75"') {
        $failures.Add("Icon '$name' must use the line width 1.75")
    }
    if ($svg -match '<(?:script|image|text|style|foreignObject)\b|(?:href|xlink:href|on[a-z]+)\s*=') {
        $failures.Add("Icon '$name' contains active, raster, text, or linked content")
    }
}
foreach ($name in $recorded.Keys) {
    if ($files.BaseName -notcontains $name) {
        $failures.Add("Icon '$name' of the catalog has no file")
    }
}

$sources = foreach ($root in @(
    "crates/argentum-desktop/src", "crates/argentum-phone/src", "crates/argentum-view/src",
    "platforms/android/app/src/main/kotlin"
)) {
    Get-ChildItem -LiteralPath (Join-Path $workspaceRoot $root) -File -Recurse |
        Where-Object { $_.Extension -in @(".rs", ".kt") -and $_.Name -ne "icons.rs" } |
        ForEach-Object { [System.IO.File]::ReadAllText($_.FullName) }
}
$sources = $sources -join "`n"
foreach ($name in $recorded.Keys) {
    if (-not $sources.Contains("`"$name`"")) {
        $failures.Add("Icon '$name' is used by neither app")
    }
}

if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "  $_" }
    throw "Icon-system validation failed with $($failures.Count) issue(s)"
}

Write-Output "Argentum icon-system validation passed for $($files.Count) icons"
