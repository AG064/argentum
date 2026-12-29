# Install on Windows

You need Windows 11, 64-bit. Nothing else needs installing: no Visual C++ runtime,
no administrator rights. With Git installed, Argentum can also show and make commits and
give a chat a copy of the project of its own.

## Steps

1. Open the [latest release](https://github.com/AG064/argentum/releases/latest).
2. Download `Argentum-0.2.0-windows-x64.msi`, and `SHA256SUMS.txt` if you want to
   check the file.
3. Optional: check the download in PowerShell and compare the result with the line
   for the file in `SHA256SUMS.txt`:

   ```powershell
   Get-FileHash .\Argentum-0.2.0-windows-x64.msi
   ```

4. Run the installer. It installs for your account only.
5. Windows SmartScreen may warn the first time, because the files are not code
   signed yet. Choose **More info**, then **Run anyway**.
6. Start Argentum from the Start menu. Continue with the [quickstart](../first-run.md).

## Other downloads

| File | When to use it |
| --- | --- |
| `Argentum-0.2.0-windows-x64.zip` | The app without installing. Unzip it anywhere and run it |
| `argentum-genesis-0.2.0-windows-x64.zip` | Only the command-line agent. See [the command line](../cli.md) |
| `argentum-genesis-desktop-control-0.2.0-windows-x64.zip` | The command-line agent with Windows desktop control, extensions and MCP |

To check where a file was built, run
`gh attestation verify FILE --repo AG064/argentum`.

## Updating later

**Settings > General > Check for updates** asks GitHub, and only when you press it.
**What is new** shows the changes, **Download** checks the file against the checksums of
the release, and **Restart and update** installs it. If that fails, the version you have
stays. Your chats, settings and permissions are kept.

![A new version in the settings](../images/update.webp)

Tested systems and requirements are in
[systems, requirements and support](https://github.com/AG064/argentum/blob/development/docs/SUPPORT_MATRIX.md).
