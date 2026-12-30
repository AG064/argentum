# Platforms

Argentum keeps platform behavior behind `argentum-platform`. The desktop app draws its
window with GPUI, and the Android app draws its screens with Jetpack Compose.

| Platform | Release files | Notes |
| --- | --- | --- |
| Windows x64 | Installer, portable zip, CLI zips | Desktop app and CLI |
| Android arm64 | APK | See [Argentum on Android](../docs/ANDROID_HOST.md) |
| Linux x64 | `.deb`, tarballs | Desktop app and CLI, tested in CI |
| macOS | None | Development stopped with 0.1.9 |
| iOS | None | No app host exists |

Support details are in [the support matrix](../docs/SUPPORT_MATRIX.md).

Android has Compose screens over the shared core, safe-area and keyboard handling, Keystore and
workspace bridges, and optional app-private on-device inference. Release APKs are
signed in CI with the project key. The repository holds no signing key.

## Disposable desktop state

The desktop host uses the operating-system application-data directory by
default. For development and screenshots, set `ARGENTUM_DATA_DIR` to an absolute
directory to relocate `argentum.db`, `logs`, `workspace.json`, local runtime
state and model paths for that process. A relative value is rejected. If the
variable is unset, the app uses the default location.

```powershell
$root = 'C:\temp\argentum-desktop-run'
$env:ARGENTUM_DATA_DIR = Join-Path $root 'data'
$env:ARGENTUM_WORKSPACE = Join-Path $root 'workspace'
cd crates/argentum-desktop
cargo run --locked
```

`ARGENTUM_DATA_DIR` relocates application state only. `ARGENTUM_WORKSPACE`
selects the workspace separately. Point both at disposable absolute paths when
testing, so your real data is not touched.

