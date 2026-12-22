# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$ast = [System.Management.Automation.Language.Parser]::ParseFile(
    (Join-Path $PSScriptRoot 'computer_use_owned_window.ps1'), [ref]$null, [ref]$null)
$function = $ast.Find({ param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -eq 'Save-OwnedPanel'
}, $false)
. ([scriptblock]::Create($function.Extent.Text))
$panel = [Windows.Forms.Panel]::new()
$file = [IO.Path]::Combine([IO.Path]::GetTempPath(), [guid]::NewGuid().ToString() + '.png')
try {
    $panel.Size = [Drawing.Size]::new(32, 24)
    $panel.BackColor = [Drawing.Color]::Navy
    Save-OwnedPanel $panel $file
    $bitmap = [Drawing.Bitmap]::new($file)
    try {
        if ($bitmap.Width -ne 32 -or $bitmap.Height -ne 24 -or
            $bitmap.GetPixel(10, 10).ToArgb() -ne [Drawing.Color]::Navy.ToArgb()) {
            throw 'Unexpected screenshot dimensions or panel pixels.'
        }
    } finally { $bitmap.Dispose() }
    'Owned-panel PNG smoke test passed.'
} finally {
    $panel.Dispose()
    if ([IO.File]::Exists($file)) { [IO.File]::Delete($file) }
}
