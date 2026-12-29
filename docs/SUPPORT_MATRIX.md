# Systems, requirements and support

What Argentum 0.2.0 runs on, what it needs, and what has been tested.

"Tested" means the release build was installed and used on that system. "Not
tested" means it may work, but nobody has checked it. Reports are welcome at
contact@ag064.eu or as GitHub issues.

## What is supported

Official support covers the release files listed below: the Argentum app, its
built-in modules and themes, and Argentum Genesis. Bugs in them are fixed in
later releases.

Extensions, MCP servers, widgets, modules, themes and other additions made by
other people, and builds changed from source, are not officially supported.
Questions about them are still welcome, and help is given when time allows.

## Downloads

| File | For |
| --- | --- |
| `Argentum-0.2.0-windows-x64.msi` | Windows installer for the desktop app and the CLI |
| `Argentum-0.2.0-windows-x64.zip` | The Windows desktop app without installing |
| `argentum_0.2.0_amd64.deb` | The Linux desktop app and the CLI, for Debian and Ubuntu |
| `Argentum-0.2.0-linux-x64.tar.gz` | The Linux desktop app without installing |
| `Argentum-0.2.0-android-arm64.apk` | The Android app |
| `argentum-genesis-0.2.0-windows-x64.zip` | Argentum Genesis, the command-line agent, for Windows |
| `argentum-genesis-0.2.0-linux-x64.tar.gz` | Argentum Genesis for Linux |
| `argentum-genesis-desktop-control-0.2.0-windows-x64.zip` | Argentum Genesis with Windows desktop control, extensions, and MCP |

For Linux, see [Linux](#linux). macOS is no longer supported: 0.1.8 was the last
release with files for it.

## Windows

| | |
| --- | --- |
| Supported | Windows 11, 64-bit (x64) |
| Tested on | Windows 11 Pro 24H2 (build 26100) on a desktop PC, and a clean Windows Sandbox on the same build with no extra runtime installed and no network |
| Not tested | Windows 10, Windows Server, Windows on ARM (x64 emulation) |
| Processor | Any 64-bit x86 processor (Intel or AMD) |
| Memory | 4 GB of RAM or more is suggested |
| Graphics | What Windows 11 itself needs is enough. The window is drawn with the graphics card |
| Other software | None. The Visual C++ runtime is not needed. Git is needed for commits, the Git part of the Changes tab, and chats in a worktree |
| Network | Needed for hosted model providers and for update checks you start yourself |
| Install | The installer needs no administrator rights and installs for the current user. The portable zip runs from any folder |

The Windows files are not code signed yet, so SmartScreen may warn the first
time you run them. Choose "More info", then "Run anyway".

### Local model add-on (Windows)

The Marketplace, or `argentum local`, downloads llama.cpp and models as separate
downloads, each quantization on its own. Nothing is downloaded until you choose one and
confirm it.
Every file is pinned by address, size, and SHA-256.

| Download | Size | Suggested free memory |
| --- | --- | --- |
| llama.cpp runtime b12650 prerelease, Vulkan build | 38.9 MB | |
| Qwen3.5 0.8B, Q8_0 | 0.83 GB | 2 GB |
| Qwen3.5 2B, Q4_K_M | 1.28 GB | 3 GB |
| Qwen3.5 4B, Q4_K_M | 2.74 GB | 5 GB |
| Inkling-2-Mini AD-Q4_K with LoRA and mmproj | 17.2 GB | Depends on GPU memory and context size |

The memory figures are estimates. A graphics card with a current Vulkan driver
makes local models faster. Small local models are fine for questions and small
edits, and much weaker than hosted models for larger coding tasks.

## Android

| | |
| --- | --- |
| Supported | Android 9 (API 28) or later on a 64-bit ARM phone or tablet (arm64-v8a) |
| Tested on | Xiaomi 13T Pro with Android 16, and the Android 16 emulator |
| Not tested | Android 9 to 15 on real devices, tablets, foldables, ChromeOS, phones with less than 8 GB of RAM |
| Not supported | 32-bit ARM and x86 phones |
| Network | Needed for hosted model providers |
| Install | Download the APK and allow your browser or file manager to install apps when Android asks. The APK is signed with the project's key |

On Android, the agent works in the app's own folder. You can grant "All files
access" in Android settings to let it reach your shared storage. Shell commands
run with the phone's built-in shell, with the same approvals as on Windows.

The local model add-on is not in the Android app. Use a hosted provider, or a
model server on your computer over your local network.

## Linux

Linux builds are built and tested in CI on every pull request. They have not been
tested by hand on a real Linux desktop yet, so treat them as previews and report what you find.

| | Linux |
| --- | --- |
| Supported | x64 with glibc 2.35 or later, such as Ubuntu 22.04, Debian 12 and Fedora 36 or later |
| Files | `Argentum-<version>-linux-x64.tar.gz` (desktop app), `argentum-genesis-<version>-linux-x64.tar.gz` (CLI), `argentum_<version>_amd64.deb` (both) |
| Tested | CI only: workspace tests on Ubuntu 24.04, release build on Ubuntu 22.04, `.deb` install and removal, desktop app start under a virtual display |
| Desktop needs | X11 or Wayland, a graphics driver with Vulkan (OpenGL may work and is not tested), fontconfig and libxkbcommon |
| Signing | Not signed |

On Linux the agent works the same way as on Windows: the same project
policy, approvals, guarded edits, restore, goals and providers. These parts
differ:

| Feature | On Linux |
| --- | --- |
| Shell commands and fixed verification runners | Run with `/bin/sh` or the runner's own program, as your own user, in their own process group, after the same approvals. Stopping a command stops its whole group. There is no memory, CPU or process-count limit like the Windows job object, and a program that deliberately leaves its group (for example with `setsid`) can outlive the command |
| API keys | Kept in the kernel key store, which holds them in memory only: a restart clears them, and they can expire a few days after you log out. Set the provider's key variable if you want a key kept. The Windows credential prompt has no equivalent, so enter keys in the terminal or in the window |
| ChatGPT plan sign-in | Opens your browser with `xdg-open` |
| Updates | The app tells you when a new version is out. Installing it from the app is Windows-only, so download the new files yourself |
| Supplemental Rust checks (`check_rust`) | Not available. They need a Windows AppContainer |
| Local model add-on | Not available. Run llama.cpp, Ollama, LM Studio or vLLM yourself and add it as a provider |
| Voice, computer use, code checks | Windows only for now. The Marketplace says so |
| Frosted and glass panels, the desktop behind the window | Windows only. The same themes have solid panels |
| Local PDF artifacts | Windows-only builds |
| MCP servers and skills | In every build, off by default. Skills and HTTPS MCP servers work. Local MCP programs (stdio) and the Playwright browser adapter are Windows-only and refused elsewhere |
| Owner-only file permission checks | Windows-only. Extension image folders and the browser adapter need them, so they refuse to start elsewhere |

The Windows-only parts are tracked in the [roadmap](../ROADMAP.md).

## Model providers

| Provider | Status |
| --- | --- |
| DeepSeek | Tested with Argentum on Windows and Android |
| OpenCode Go | Tested with Argentum on Windows |
| OpenRouter | In the tested list, with a free model catalog. A live run against the service is still to be recorded |
| ChatGPT plan | Supported, with a browser sign-in from the window or the CLI |
| Anthropic | Supported through its native Messages API |
| OpenAI, Azure OpenAI, Google Gemini, MiniMax, Groq, Mistral, xAI, and the other hosted entries | Supported. Listed below the tested ones until they have been run against Argentum |
| llama.cpp, LM Studio, Ollama, vLLM | Supported on your own computer |
| Any OpenAI-compatible server | Supported with an address and model you enter, when it needs no API key. Keys are stored only for the presets |
| Amazon Bedrock, Google Vertex AI | Not supported, because they need a cloud sign-in instead of an API key |

Context sizes come from a size you set by hand, then a built-in table for known models,
then the provider's own model list when it reports one, such as OpenCode Go, OpenRouter,
Venice and Chutes. Set a size in Settings > Models, on the page of the provider, or with
`argentum provider budget`. A size you set by hand always wins. The full list of fields
is in [PROVIDERS.md](PROVIDERS.md#context-sizes).

A model needs tool calling to work as a coding agent. Every preset, with its
address, default model, and key variable, is in [PROVIDERS.md](PROVIDERS.md).

## Optional features

| Feature | Where |
| --- | --- |
| Windows computer use | In the app and the CLI, off by default. The reviewed application adapter is in the `argentum-genesis-desktop-control` download. See [WINDOWS_APPLICATION_CONTROL.md](WINDOWS_APPLICATION_CONTROL.md) |
| Android phone use | In the Android app, off by default. See [ANDROID_HOST.md](ANDROID_HOST.md#phone-use) |
| MCP servers and skills | In every download, off by default. On Android, MCP servers over HTTPS only, and no local MCP programs. See [EXTENSIONS_BROWSER.md](EXTENSIONS_BROWSER.md) |
| Playwright browser adapter | In the `argentum-genesis-desktop-control` download, Windows only. Node.js and the browser are installed separately |
| Local PDF artifacts | Build from source. See [LOCAL_ARTIFACTS.md](LOCAL_ARTIFACTS.md) |
| On-device models on Android | Build from source. See [ANDROID_HOST.md](ANDROID_HOST.md) |

No release file contains credentials, user data, or model weights.
