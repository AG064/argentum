# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
# Explicitly invoked, owned-window screenshot probe; never reads the desktop.
function Save-OwnedPanel {
    param([Windows.Forms.Control]$Panel, [string]$Path)
    if ($Panel.Width -lt 1 -or $Panel.Height -lt 1 -or $Panel.Width -gt 2048 -or $Panel.Height -gt 2048) {
        throw 'Panel dimensions are outside the allowed bounds.'
    }
    $bitmap = [Drawing.Bitmap]::new($Panel.Width, $Panel.Height)
    try {
        $Panel.DrawToBitmap($bitmap, [Drawing.Rectangle]::new(0, 0, $Panel.Width, $Panel.Height))
        $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = [Windows.Forms.Form]::new()
try {
    $form.Text = 'Argentum screenshot probe'
    $form.ClientSize = [Drawing.Size]::new(420, 200)
    $panel = [Windows.Forms.Panel]::new()
    $panel.Location = [Drawing.Point]::new(12, 12)
    $panel.Size = [Drawing.Size]::new(396, 126)
    $panel.BackColor = [Drawing.Color]::Navy
    $label = [Windows.Forms.Label]::new()
    $label.Text = 'Synthetic content. Only this panel will be captured.'
    $label.AutoSize = $true
    $label.ForeColor = [Drawing.Color]::White
    $panel.Controls.Add($label)
    $form.Controls.Add($panel)

    $button = [Windows.Forms.Button]::new()
    $button.Location = [Drawing.Point]::new(12, 152)
    $button.Size = [Drawing.Size]::new(280, 32)
    $button.Text = 'Save one screenshot of this panel...'
    $button.Add_Click({
        $dialog = [Windows.Forms.SaveFileDialog]::new()
        try {
            $dialog.Filter = 'PNG image (*.png)|*.png'
            $dialog.DefaultExt = 'png'
            $dialog.OverwritePrompt = $true
            if ($dialog.ShowDialog($form) -eq [Windows.Forms.DialogResult]::OK) {
                try { Save-OwnedPanel $panel $dialog.FileName }
                catch { [void][Windows.Forms.MessageBox]::Show($form, $_.Exception.Message, 'Screenshot not saved') }
            }
        } finally { $dialog.Dispose() }
    })
    $form.Controls.Add($button)
    [void]$form.ShowDialog()
} finally { $form.Dispose() }
