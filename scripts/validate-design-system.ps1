# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064

# Rules of the interface that a compiler does not know: colors come from the theme, the
# question before a permission keeps its own colors, what is pressed on a phone is large
# enough, texts use plain characters, and the brand files are the ones of the source image.

[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$windowRoot = Join-Path $workspaceRoot "crates/argentum-desktop/src"
$phoneRoot = Join-Path $workspaceRoot "crates/argentum-phone/src"
$screenRoot = Join-Path $workspaceRoot "platforms/android/app/src/main/kotlin/com/argentum"
$brandScript = Join-Path $PSScriptRoot "brand_assets.py"
$failures = [System.Collections.Generic.List[string]]::new()

function Get-Sources {
    param([string]$Root, [string]$Extension, [string[]]$Except = @())

    $files = @(
        Get-ChildItem -LiteralPath $Root -File -Recurse |
            Where-Object {
                $_.Extension -eq $Extension -and
                $_.Name -notin $Except -and
                $_.FullName -notmatch '[\\/]tests(?:[\\/]|\.rs$)'
            }
    )
    if ($files.Count -eq 0) {
        throw "No $Extension files under $Root"
    }
    return $files
}

function Add-MatchFailures {
    param([System.IO.FileInfo[]]$Files, [string]$Pattern, [string]$Message)

    $rule = [regex]::new($Pattern, [System.Text.RegularExpressions.RegexOptions]"Multiline")
    foreach ($file in $Files) {
        $text = [System.IO.File]::ReadAllText($file.FullName)
        foreach ($match in $rule.Matches($text)) {
            $lineNumber = $text.Substring(0, $match.Index).Split("`n").Count
            $relative = [System.IO.Path]::GetRelativePath($workspaceRoot, $file.FullName)
            $failures.Add("$Message at ${relative}:$lineNumber")
        }
    }
}

$textFiles = @(
    Get-ChildItem -LiteralPath $workspaceRoot -File |
        Where-Object { $_.Extension -in @(".md", ".toml", ".yml", ".yaml") }
    foreach ($relativeRoot in @(".github", "crates", "docs", "platforms/android/app/src", "scripts")) {
        Get-ChildItem -LiteralPath (Join-Path $workspaceRoot $relativeRoot) -File -Recurse |
            Where-Object {
                $_.Extension -in @(".json", ".kt", ".md", ".ps1", ".py", ".rs", ".toml", ".yml", ".yaml") -and
                $_.FullName -notmatch '[\\/](?:legacy|target|build|node_modules)[\\/]'
            }
    }
)
Add-MatchFailures -Files $textFiles -Pattern '[\u2013\u2014]' -Message "Em dash and en dash characters are forbidden"
Add-MatchFailures -Files $textFiles -Pattern '[\u2600-\u27BF]|\p{Cs}' -Message "Emoji characters are forbidden"

$rustFiles = @(
    foreach ($crate in @("argentum-desktop", "argentum-host", "argentum-phone", "argentum-runtime", "argentum-view")) {
        Get-ChildItem -LiteralPath (Join-Path $workspaceRoot "crates/$crate") -File -Recurse |
            Where-Object { $_.Extension -in @(".rs", ".toml") -and $_.FullName -notmatch '[\\/]target[\\/]' }
    }
)
Add-MatchFailures -Files $rustFiles -Pattern '(?i)(?:^|["''])(?:\.\.[\\/])*legacy[\\/]' -Message "Active source references the legacy tree"

# A color written where it is used does not change with the theme.
$window = Get-Sources -Root $windowRoot -Extension ".rs" -Except @("theme.rs")
$phone = Get-Sources -Root $phoneRoot -Extension ".rs" -Except @("look.rs")
$screen = Get-Sources -Root $screenRoot -Extension ".kt" -Except @("Look.kt")
Add-MatchFailures -Files $window -Pattern '\brgba?\(\s*0x|\bhsla?\(\s*[0-9]' -Message "Colors of the window belong in theme.rs"
Add-MatchFailures -Files $phone -Pattern '"#[0-9A-Fa-f]{6,8}"' -Message "Colors of the phone belong in look.rs"
Add-MatchFailures -Files $screen -Pattern '\bColor\(\s*0x' -Message "Colors of the phone belong in Look.kt"

# A permission is asked for in colors that no theme and no agent can change.
foreach ($trust in @(
    @{ File = "crates/argentum-desktop/src/theme.rs"; Name = "pub struct Trust" },
    @{ File = "crates/argentum-phone/src/look.rs"; Name = "trust" },
    @{ File = "platforms/android/app/src/main/kotlin/com/argentum/Look.kt"; Name = "Trust" }
)) {
    $path = Join-Path $workspaceRoot $trust.File
    if (-not [System.IO.File]::ReadAllText($path).Contains($trust.Name)) {
        $failures.Add("The fixed colors of a permission question are missing in $($trust.File)")
    }
}

# What is pressed with a finger is at least 48 dp high.
$screenText = ($screen + (Get-Item -LiteralPath (Join-Path $screenRoot "Look.kt")) |
    ForEach-Object { [System.IO.File]::ReadAllText($_.FullName) }) -join "`n"
if ($screenText -notmatch 'val TOUCH(?:\s*:\s*Dp)?\s*=\s*48\.dp') {
    $failures.Add("TOUCH, the least height of what is pressed on a phone, must be 48.dp")
}

if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "  $_" }
    throw "Design-system validation failed with $($failures.Count) issue(s)"
}

$python = Get-Command python -ErrorAction SilentlyContinue
if ($null -ne $python) {
    & $python.Source $brandScript
}
else {
    $py = Get-Command py -ErrorAction SilentlyContinue
    if ($null -eq $py) {
        throw "Python with Pillow 12.2.0 is required to verify brand assets"
    }
    & $py.Source -3 $brandScript
}
if ($LASTEXITCODE -ne 0) {
    throw "Brand asset validation failed with exit code $LASTEXITCODE"
}

Write-Output "Argentum design-system validation passed for $($window.Count + $phone.Count + $screen.Count) interface files"
