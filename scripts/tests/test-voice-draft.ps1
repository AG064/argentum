# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
[CmdletBinding()]
param([string]$Executable = '')
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/../..").Path
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$speech = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET/assembly/GAC_MSIL/System.Speech/v4.0_4.0.0.0__31bf3856ad364e35/System.Speech.dll'
$stage = Join-Path ([IO.Path]::GetTempPath()) ('argentum-voice-test-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    if (!$Executable) {
        $Executable = "$stage\argentum-voice.exe"
        & $compiler /nologo /target:exe /optimize+ "/out:$Executable" "/reference:$speech" /reference:System.Windows.Forms.dll "$root\platforms\windows\voice\VoiceDraft.cs"
        if ($LASTEXITCODE -ne 0) {throw 'Voice helper build failed'}
    }
    & $compiler /nologo "/out:$stage\fixture.exe" "/reference:$speech" "$root\platforms\windows\voice\SpeechFixture.cs"
    if ($LASTEXITCODE -ne 0) {throw 'Fixture build failed'}
    & "$stage\fixture.exe" "$stage\speech.wav"
    if ($LASTEXITCODE -ne 0) {throw 'Fixture synthesis failed'}
    $r = & $Executable --wave "$stage\speech.wav" --transcript-only
    if ($LASTEXITCODE -ne 0 -or $r -notmatch 'quick brown fox') {throw 'Unexpected fixture transcript'}
    Write-Output "Recognized synthetic fixture: $r"
    & $Executable --wave '\\invalid.example\voice.wav' --transcript-only
    if ($LASTEXITCODE -ne 1) {throw 'Remote WAV input was not rejected'}
} finally {
    # Delete only the three known files created in this uniquely named directory.
    foreach ($name in @('argentum-voice.exe','fixture.exe','speech.wav')) {
        $file = Join-Path $stage $name
        if (Test-Path -LiteralPath $file) {Remove-Item -LiteralPath $file}
    }
    [IO.Directory]::Delete($stage)
}
