# Install on Linux and macOS

Linux and macOS are new in 0.1.5. They pass the same tests as Windows in CI, but
have not been tested by hand on a real Linux desktop or Mac yet. Reports about
what works and what does not are welcome as
[GitHub issues](https://github.com/AG064/argentum/issues).

Download from the
[latest release](https://github.com/AG064/argentum/releases/latest), with
`SHA256SUMS.txt` if you want to check the files. Check a file with
`sha256sum FILE` (Linux) or `shasum -a 256 FILE` (macOS).

## Linux

You need x64 Linux with glibc 2.35 or later, such as Ubuntu 22.04, Debian 12 or
Fedora 36, and an X11 or Wayland desktop.

| File | What it is |
| --- | --- |
| `argentum_0.1.5_amd64.deb` | The desktop app (`argentum-desktop`) and the command-line agent (`argentum`), for Debian and Ubuntu |
| `Argentum-0.1.5-linux-x64.tar.gz` | The desktop app without installing |
| `argentum-genesis-0.1.5-linux-x64.tar.gz` | Only the command-line agent |

On Debian or Ubuntu:

```sh
sudo apt install ./argentum_0.1.5_amd64.deb
```

Then start Argentum from your app menu, or run `argentum-desktop`. On other
systems, unpack a tarball and run the program inside it.

Provider keys are kept in the Linux kernel key store, in memory only: a restart
clears them. Set the provider's key variable, such as `DEEPSEEK_API_KEY`, if you
want a key kept.

## macOS

You need macOS 11 or later.

| File | What it is |
| --- | --- |
| `Argentum-0.1.5-macos-arm64.tar.gz` | The app for Apple silicon (M1 and later) |
| `Argentum-0.1.5-macos-x64.tar.gz` | The app for Intel Macs |
| `argentum-genesis-0.1.5-macos-arm64.tar.gz`, `argentum-genesis-0.1.5-macos-x64.tar.gz` | Only the command-line agent |

Unpack the file and move `Argentum.app` to Applications. The app is not signed or
notarized, so macOS blocks it the first time: Control-click it and choose
**Open**, or run `xattr -d com.apple.quarantine Argentum.app`.

Provider keys are kept in the macOS Keychain.

## What is different from Windows

The local model add-on, desktop control and installing updates from the app are
Windows-only for now. The app still tells you when a new version is out, so
download the new files yourself. The full list is in
[the support matrix](https://github.com/AG064/argentum/blob/development/docs/SUPPORT_MATRIX.md#linux-and-macos).

Then continue with [first run and the project folder](../first-run.md).
