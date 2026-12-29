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
| `argentum_0.2.0_amd64.deb` | The desktop app (`argentum-desktop`) and the command-line agent (`argentum`), for Debian and Ubuntu |
| `Argentum-0.2.0-linux-x64.tar.gz` | The desktop app without installing |
| `argentum-genesis-0.2.0-linux-x64.tar.gz` | Only the command-line agent |

On Debian or Ubuntu:

```sh
sudo apt install ./argentum_0.2.0_amd64.deb
```

Then start Argentum from your app menu, or run `argentum-desktop`. On other
systems, unpack a tarball and run the program inside it.

Keys of providers are kept in the key store of the Linux kernel, in memory only, so a
restart clears them. Set the variable of the provider, such as `DEEPSEEK_API_KEY`, if you
want a key to stay.

## What is different from Windows

These are there on Windows only for now: models that Argentum runs itself, voice, computer
use, code checks, MCP servers that run as a program, and frosted or glass panels. A model
from LM Studio, Ollama or llama-server works. **Check for updates** tells you about a new
version, and you download it yourself. The full list is in
[the support matrix](https://github.com/AG064/argentum/blob/development/docs/SUPPORT_MATRIX.md#linux).

Then continue with the [quickstart](../first-run.md).
