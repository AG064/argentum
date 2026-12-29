# Argentum on Android

Android runs the same runtime, store and harness as the desktop app, and its screens
follow the same rules as the window. They are written in Kotlin with Jetpack Compose.

| Part | What it does |
| --- | --- |
| `crates/argentum-view` | What the window and the phone share: chats, settings, the Marketplace, themes and texts |
| `crates/argentum-phone` | Turns that into finished parts of a phone's screen and takes what was pressed. Tested without a phone |
| `crates/argentum-android` | Starts the core for the process and passes parts and presses between Rust and Kotlin |
| `crates/argentum-platform` | Android Keystore and the app's own folder |
| `platforms/android` | The Gradle project: the screens in Kotlin, and Java for voice, phone use, keys and sharing |

A part of the screen, such as the message box or a page, is a small JSON document with
every text, icon and button in it. The screens hold no rules of their own: whether
something may be pressed, what it does and what it is called is decided in Rust. An
approval is answered in Rust too, and a touch does not count while another application
covers the screen.

The core outlives the screen. While the agent works, a foreground service with a
notification keeps the app alive in the background, and it ends with the work.

## What works

- First run: choose a provider and save a key in Android Keystore, or describe an
  OpenAI compatible server with its address, model and context size.
- Chat with streamed replies.
- The keyboard opens only when you tap a field, and the layout moves above it.
- Rotation keeps the conversation. A wide screen shows the chats beside the chat.
- Settings, the Marketplace, themes, widgets, usage and limits.
- A run goes on while another app is open. A notification says when it needs an answer
  and when it is done.
- Force-stopping the app and opening it again. Startup recovers the previous run
  once the database lock shows it has ended. A second running copy is refused.

On-device models are an optional build feature (see
below) and are not in the release APK.

## Build

You need a JDK 17, the Android SDK with NDK 27.0.12077973, `cargo-ndk`, and the
Rust targets `aarch64-linux-android` and `x86_64-linux-android`. Set `ANDROID_HOME`.
`GRADLE_USER_HOME`, `ANDROID_USER_HOME` and `ANDROID_AVD_HOME` move the Gradle and
Android user folders if you want them elsewhere.

```powershell
platforms\android\gradlew.bat -p platforms\android --no-daemon --dependency-verification=strict assembleDebug
```

This builds a debug APK with both ABIs, which is large and slow to start. For a
phone, build only arm64 with an optimized native library and package it as a debug
APK:

```powershell
$env:ANDROID_JAR = "$env:ANDROID_HOME\platforms\android-36\android.jar"
cargo ndk -t arm64-v8a -P 28 -o platforms/android/app/build/generated/rustJniLibs/debug build -p argentum-android --lib --release --locked
platforms\android\gradlew.bat -p platforms\android --no-daemon assembleDebug -x buildRustDebug
```

Add `-PkeepNativeSymbols=true` to keep native symbols, so a Rust panic in logcat
has a readable backtrace.

Delete `platforms/android/app/build/outputs/apk/debug/app-debug.apk` first.
Incremental packaging otherwise keeps the old file's dead space, and the APK grows
to several times its real size.

### Emulator UI tests

The `Android emulator` workflow runs these on every pull request that touches
the app. To run them yourself, start an x86_64 emulator, then build the debug
APK for x86_64 with its test APK, and run the script with a free port:

```powershell
platforms\android\gradlew.bat -p platforms\android --no-daemon :app:assembleDebug :app:assembleDebugAndroidTest -PuiTests=true -PdebugAbis=x86_64
python ci/pull-request/fake_provider.py --port 18080 --port-file port.txt
bash platforms/android/test/run-emulator-tests.sh platforms/android/app/build/outputs/apk/debug/app-debug.apk platforms/android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk 18080 emulator-results
```

The tests read the screen the way a screen reader does and press what it names, so they
also show that every control has a name. They check that the app opens, that the first
start accepts a server on `127.0.0.1`, that Settings opens, that the Back key closes
Settings and then the list of chats without leaving the app, and that a message reaches
the fake provider and its reply is shown. The on-screen keyboard is not covered. The app
has no code for the tests.

### Samples

`-Psample=true` builds an app that shows samples in place of a project, for pictures and
for looking at the screens. It needs no provider and stores nothing.

### On-device inference

Off by default. It adds tens of megabytes and needs Vulkan C++ headers
(`VULKAN_INCLUDE_DIR`), which the NDK does not ship. Build it in with
`-PonDeviceInference=true` for Gradle, or `--features on-device-inference` for
`cargo ndk`. Without it, the llama.cpp choice is hidden.

## Commands

The agent can run commands on Android with `execute_argv` and `execute_shell`,
with the same approval as on desktop. Android's app sandbox is the outer
boundary: commands run as the app's own Linux user and SELinux domain. Each
command gets:

- the workspace as its working directory: the app's private folder by default,
  or the folder chosen in Internal storage (see Workspace folder below),
- `/system/bin/sh` as the shell,
- an environment cleared to Android's fixed system `PATH`, a few Android folder
  variables and the allowed overrides,
- the desktop timeout and output limits,
- its own process group, killed on cancel, timeout or finish.

A shell command may span several lines. The approval shows the whole command as
it will run. When a command fails, the agent gets its exit code, a note that it
timed out or was cancelled, or a category and reason when it could not start,
such as a refused argument or a missing program.

Only Android's built-in tools are available (toybox: `ls`, `cat`, `grep`, `sed`,
`find`, `uname`, `getprop` and similar). Android does not let apps run binaries
from their own storage, so a program saved in the workspace cannot run, though
`sh script.sh` can. A process that deliberately leaves its process group can
outlive the command, but stays inside the app sandbox and ends when Android stops
the app. Git and the verification tools are not offered, because Android has no
Git or Rust toolchain.

The process tests run on a connected device. Build them, push the binary, and run
it from the shell user:

```powershell
cargo ndk -t arm64-v8a -P 28 test -p argentum-execution --lib --locked --no-run
adb push <test binary from the output> /data/local/tmp/argentum-execution-tests
adb shell chmod 755 /data/local/tmp/argentum-execution-tests
adb shell "cd /data/local/tmp && TMPDIR=/data/local/tmp ./argentum-execution-tests process_group_tests"
```

## Workspace folder

Argentum works in its own private folder by default. Other apps cannot see it.

To work in a folder other apps can also open, such as one under Documents:

1. Tap **Argentum** at the top of the list of chats, then **Open another folder**. The
   folder under the message box leads there too. The first time, Argentum asks for All
   files access and opens Android's screen for it. Turn it on and come back.
2. Pick a folder in the internal storage. Argentum opens it at once.

With All files access on, Android lets the Argentum app read and change every
file in Internal storage. The agent itself stays limited to the chosen folder by
the same broker, approvals and change records as on desktop. The file tools,
commands, Git inspection and change review work there unchanged, since it is an
ordinary path.

Refused: folders on an SD card or USB drive, Downloads and cloud providers in the
picker (they have no real path), the whole of Internal storage, and anything
under `Android/`, where other apps keep their files.

If All files access is turned off later, or the folder is deleted, Argentum says so and
offers the list of projects. The app's own folder always works. Chats stay with the
folder they belong to.

Commands still run as the app's own user with Android's built-in tools. Shared
storage does not allow running programs from it, so scripts there run as
`sh script.sh`.

Argentum is distributed as an APK from GitHub, not Google Play, which restricts
All files access.

## Phone use

Phone use is [computer use](WINDOWS_APPLICATION_CONTROL.md) for the phone. You ask for
something, and the agent opens an application, reads what it shows and presses its
controls. It uses the same two tools and the same steps as on Windows.

To turn it on:

1. Turn on Phone use in the Marketplace.
2. Tap Open settings there and turn on Argentum phone use in the settings of Android.
   Android calls this a restricted setting for applications from outside a store. If it
   refuses, open the app info of Argentum, choose Allow restricted settings in the menu,
   and try again.

`desktop_look` lists the applications that have an icon. With the name of one, it
opens that application and reads its controls. `desktop_run` carries out up to 32
steps in one application: `press`, `click`, `set`, `type`, `check`, `expand`,
`collapse`, `scroll`, `wait`, and `keys` for Back, Home and Enter. Enter needs Android
11 or later. The result lists what changed.

- It works through the accessibility interface of Android. It takes no picture of the
  screen, so any model that can call tools can use it. What an application draws
  itself, such as a game, is not readable.
- While a run uses the phone, there is a frame around the screen, a ring on the
  control in use, a cursor that says each step, and an Argentum: Stop button over the
  clock in the status bar. They have the accent color of your theme and the language of
  the app. The frame and the ring let every touch through. Stop ends phone use for that run.
- When a step needs your approval, Argentum comes to the front and asks. After you
  allow it, the application comes back.
- A run stays in one application and stops when another one comes to the front.
- Argentum itself, Android settings, permission questions, known application stores and
  installers, the status bar, terminals and known password managers are never read or pressed, and neither are
  password fields.
- Before it presses something, it checks that the control still says what it said when
  it was read.
- Nothing works while the phone is locked.

The rules are in `crates/argentum-extensions/src/phone.rs`, tested without a phone. The
Android side is `ArgentumPhoneUse.java`.

## Session export

Export in the menu of a chat writes it as JSON: messages, reasoning, usage, and every stored event.
Saved provider keys, provider keys set in the environment, and the device
identity key are removed by exact value, along with the values of fields named
like credentials and text shaped like common keys or tokens. If a saved key
would still be in the output, the export stops.

On Android the file goes to the app's cache and the share sheet opens, so you
can save it to Files or attach it to a bug report. Only the latest export is
kept. A private content provider (`ArgentumExportProvider`, not exported)
serves it read only, and only to the app you pick, through the share intent's
one-time read grant. Nothing leaves the phone until you pick a destination.

## Try it on a phone

1. Enable USB debugging, then `adb install -r <apk>`, or copy the APK to the phone
   and open it.
2. On the first start, choose a provider and paste your key, or choose your own server to
   use one on your PC.
3. For a server on your PC, start it on the network, for example
   `llama-server -m model.gguf --host 0.0.0.0 --port 8080 --ctx-size 32768`, then
   enter `http://<pc-address>:8080/v1`, the model name, and the same context size.
   Argentum accepts `http://` and `https://` addresses for this server. Use plain
   `http://` only on a network you trust.

Release APKs are signed in CI with the project key. A debug build is signed with
the local debug key and is for testing.
