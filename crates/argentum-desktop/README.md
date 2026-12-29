# Argentum desktop

Argentum is an AI coding agent in a native window. You choose the model, it works in your
project, and it asks before it does anything your permissions do not allow. It is written
in Rust and draws its own window, with no web view and no JavaScript runtime.

[Back to the project overview](../../README.md) |
[Argentum Genesis CLI](../argentum-cli/README.md) |
[All documentation](../../docs/README.md)

## Get it

The [releases page](https://github.com/AG064/argentum/releases/latest) has an installer
and a zip for Windows x64, and a `.deb` and a tarball for Linux x64. The files are not code
signed, so Windows may warn the first time. What works on each system is in
[the support matrix](../../docs/SUPPORT_MATRIX.md).

## Run it from source

You need [rustup](https://rustup.rs), Git, and the MSVC C++ build tools on Windows. The app
is a Cargo workspace of its own with a newer Rust than the rest, which rustup installs when
you start it from this folder:

```powershell
git clone https://github.com/AG064/argentum.git
cd argentum/crates/argentum-desktop
cargo run
```

On Ubuntu it also needs `libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev
libwayland-dev libx11-xcb-dev`.

`cargo run -- --sample` shows made-up chats and needs no data, no provider and no network.

To keep a trial away from your real data, set a data folder and a project before you start.
`ARGENTUM_DATA_DIR` must be an absolute path.

```powershell
$env:ARGENTUM_DATA_DIR = 'C:\state\argentum-trial'
$env:ARGENTUM_WORKSPACE = 'C:\projects\example'
cargo run
```

## What is in the window

- **First start:** a folder, a model, permissions, what to bring in from other apps, and the
  look. Everything but the folder can be skipped.
- **Chats:** several work side by side. Each can be renamed, pinned, archived, continued in
  a new chat, or work in a Git worktree of its own.
- **The conversation:** each step as it happens. When the work is done, the steps fold into
  one line above the answer. Open it to see them again, with the changes of every file.
- **Approvals:** the exact command, file or address, with "Allow once", "Always allow" and
  "Deny". They keep their own colors whatever the theme is.
- **Going back:** edit a message you sent, and the files it changed go back with it. Steps
  such as commits can be taken back too.
- **Side panel:** the plan and the time, changes, files, and what fills the context.
- **Settings:** seven pages with a search. Every change can be taken back, and shows whether
  you or the agent made it.
- **Marketplace:** modules, skills, MCP servers, local models and themes. Getting something
  never turns it on, and its page shows what it can reach before you do.
- **Search:** `Ctrl K` finds chats, settings, actions and what was said.
- **Look:** 23 themes, your own colors, fonts, text size and spacing, and what is shown.
- **Languages:** English, German and Russian.

The agent can change the look and most settings when you ask it to. It cannot change
permissions, limits, keys, paired devices or modules.

## Updates

Settings > General looks for an update only when you click. The app checks the SHA-256 sum
published with the release and goes back to the old version if the new one cannot start. To
see where a file was built, run `gh attestation verify FILE --repo AG064/argentum`.

## Good to know

- **One window at a time:** only one Argentum can use the data. A second one says so and
  leaves the data alone.
- **After a crash** the next start recovers by itself. It records the interrupted work and
  replays nothing. A run that may have changed something waits for your review.
- **Older data** is upgraded when it is opened, and older versions cannot open it
  afterwards. Keep a copy of the data folder if you want to go back.
- **Graphics:** the window needs a graphics driver with Direct3D 11 on Windows or Vulkan or
  OpenGL on Linux. If it cannot open, a message says so.

## Where the code is

| Path | What |
| --- | --- |
| `crates/argentum-desktop` | The window: how things look and what a click does |
| [`crates/argentum-view`](../argentum-view/) | What the window shows, without a toolkit: chats, settings, Marketplace, texts and languages |
| [`crates/argentum-cli`](../argentum-cli/) | The host that starts the runtime, shared with the terminal |

The design rules are in [Interface 0.2.0](../../docs/design/INTERFACE_020.md).

The tests press and type in a window that is never shown. The same way it draws pictures of
every page into a folder:

```powershell
cargo test --features pictures
cargo run --features pictures -- --pictures C:\temp\pictures
```
