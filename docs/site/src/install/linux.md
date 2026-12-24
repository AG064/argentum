# Install on Linux

The Linux version passes the same tests as Windows in CI, but has not been tested by
hand on a real Linux desktop yet. Reports about what works and what does not are
welcome as
[GitHub issues](https://github.com/AG064/argentum/issues).

Download from the
[latest release](https://github.com/AG064/argentum/releases/latest), with
`SHA256SUMS.txt` if you want to check the files. Check a file with
`sha256sum FILE`.

There is no macOS version. 0.1.8 was the last release with files for it.

## Install

You need x64 Linux with glibc 2.35 or later, such as Ubuntu 22.04, Debian 12 or
Fedora 36, and an X11 or Wayland desktop.

| File | What it is |
| --- | --- |
| `argentum_0.1.10_amd64.deb` | The desktop app (`argentum-desktop`) and the command-line agent (`argentum`), for Debian and Ubuntu |
| `Argentum-0.1.10-linux-x64.tar.gz` | The desktop app without installing |
| `argentum-genesis-0.1.10-linux-x64.tar.gz` | Only the command-line agent |

On Debian or Ubuntu:

```sh
sudo apt install ./argentum_0.1.10_amd64.deb
```

Then start Argentum from your app menu, or run `argentum-desktop`. On other
systems, unpack a tarball and run the program inside it.

Provider keys are kept in the Linux kernel key store, in memory only: a restart
clears them. Set the provider's key variable, such as `DEEPSEEK_API_KEY`, if you
want a key kept.

## What is different from Windows

The local model add-on, desktop control and installing updates from the app are
Windows-only for now. The app still tells you when a new version is out, so
download the new files yourself. The full list is in
[the support matrix](https://github.com/AG064/argentum/blob/development/docs/SUPPORT_MATRIX.md#linux).

Then continue with [first run and the project folder](../first-run.md).
