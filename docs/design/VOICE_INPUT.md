<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Voice input

Status: design proposal. No product code. Written 2026-12-17 against
`development` at 0.1.6. It answers the "Inputs: voice input" item in
[ROADMAP.md](../../ROADMAP.md) (planned after 0.1.5) and issue
[#111](https://github.com/AG064/argentum/issues/111).

Read first: [AGENTS.md](../../AGENTS.md), [SECURITY.md](../../SECURITY.md),
[docs/AGENT_MODULES.md](../AGENT_MODULES.md), [docs/UI_MODULES.md](../UI_MODULES.md),
[docs/LOCAL_MODEL_ADDON.md](../LOCAL_MODEL_ADDON.md), and
[MODULE_CATEGORIES.md](MODULE_CATEGORIES.md) for how a capability is split into
a category and a module.

This document changes none of the rules in those files. Where it needs one, it
says so and asks the owner in section 14.

## 1. Summary

The user presses a microphone button in the composer, or holds a key, speaks, and
the transcript lands in the prompt box. The user reads it, edits it if needed, and
sends it with the usual Send. Voice never sends a message, never approves anything,
and never changes a setting.

Decisions proposed here:

1. **Local first.** The default engine runs on the user's machine: whisper.cpp
   (MIT) through a Rust binding, with a small model downloaded only when the user
   asks. No audio leaves the machine with the default engine.
2. **Remote engines are opt-in.** An OpenAI-compatible transcription endpoint, or
   another provider the user picked, can be used only after the user turns it on,
   names the host, and approves that host the first time. The audio then goes to
   that host and nowhere else.
3. **Transcribe on stop first, streaming later.** Phase 1 records a clip, then
   transcribes it. Streaming partial text comes after the basic path works.
4. **One module, one switch.** Voice input is an interface module with its own
   switch, off by default. Its engine is a separate, swappable part behind a trait.
5. **Nothing stored by default.** Audio stays in memory for one clip and is dropped
   after transcription. No audio file, no audio in the event log, no audio in
   exports.
6. **Capture behind a trait, tested without a microphone.** Tests feed recorded PCM
   fixtures and a fake clock, so CI never needs a device.

## 2. Goals and non-goals

Goals:

- Speak a prompt on Windows, Linux, macOS and Android, and see the text in the
  composer before it is sent.
- Keep the private default: no audio leaves the device, no telemetry, no account.
- Show clearly when the microphone is live and what happens to the audio.
- Work with the keyboard and with screen readers, and keep the typed path
  unchanged.
- Keep the binary small when voice is not used: the engine is a Cargo feature, off
  by default, as the Android llama engine is today.

Non-goals (for the first releases):

- Talking back: text to speech is a separate item (ROADMAP "Voice", read-aloud).
  Argentum's own voice, Warden Titan, is described in `docs/AGENT_MODULES.md`.
- Voice commands that approve, deny or change settings. Spoken words are user text
  and get no extra authority. The approval prompt stays the only place to approve.
- Always-listening or wake words. The mic runs only while the user holds the key or
  has pressed the button and the state says so.
- Speaker identification, diarization, and punctuation models beyond what the
  engine gives.
- Voice input from a paired phone into a desktop host. A paired device captures on
  its own microphone and sends its text, which is covered under section 8.

## 3. Platforms

| Platform | Capture | Engine (default) | Permission | Phase |
| --- | --- | --- | --- | --- |
| Windows x64 (desktop) | cpal, WASAPI | whisper.cpp, local | Windows Settings > Privacy and security > Microphone, including "Let desktop apps access your microphone". No prompt in the app itself | 1 |
| Linux x64 (desktop) | cpal, ALSA (PipeWire and PulseAudio through their ALSA layers) | whisper.cpp, local | No system prompt for a normal app. A sandboxed package (Flatpak, Snap) needs its portal or device permission | 2 |
| macOS (Apple silicon, Intel) | cpal, CoreAudio | whisper.cpp, local | Info.plist key `NSMicrophoneUsageDescription` and the system prompt on first use. The app must carry the key or it cannot ask | 2 |
| Android arm64 | Java `AudioRecord` in the Android host, PCM passed over JNI (preferred), or cpal's AAudio backend | whisper.cpp, local, built for Android | Runtime permission `RECORD_AUDIO`, requested by the host Activity | 3 |
| CLI (`argentum chat`, `argentum run`) | cpal, same as desktop | whisper.cpp, local | As the OS | 2 (see 10.3) |
| Paired phone driving a desktop | Phone's own capture and engine | Phone's engine | Phone's own permission | Not in scope (section 8.4) |

Notes:

- cpal's AAudio backend needs Android 8.0 (API 26) or later in its current
  release, per the cpal documentation. Check the app's `minSdk` before choosing
  cpal on Android. The Java `AudioRecord` route avoids the native audio stack and
  keeps the permission request in the host's own code, which is why it is
  preferred.
- Android's `AudioRecord` requires `RECORD_AUDIO` before an instance can be
  created. The Android docs classify the permission as dangerous, so the app must
  request it at run time ([Android MediaRecorder guide](https://developer.android.com/media/platform/mediarecorder)).

## 4. Audio capture

### 4.1 Options

| Option | License | Platforms | Notes |
| --- | --- | --- | --- |
| [cpal](https://github.com/RustAudio/cpal) | Apache-2.0 ([source](https://docs.rs/crate/cpal/latest/source/README.md)) | Windows (WASAPI), Linux (ALSA), macOS (CoreAudio), Android (AAudio), iOS, others | The usual Rust choice. Callbacks run on a realtime thread, so the callback must not allocate or lock. Android needs API 26 for its AAudio backend in current releases. Its `realtime` feature raises the callback priority. |
| Android `AudioRecord` through the host (Kotlin/Java, JNI) | Android platform | Android | Permission and lifecycle live in the host Activity, where the app already handles Back, pausing and the foreground state. Adds a small JNI surface, which the Rust side must treat as untrusted input (sizes and sample rates are checked). |
| Other crates (`rodio` input, raw `windows`, `alsa`, `coreaudio-rs`) | Varies | Varies | Not chosen. `rodio` is aimed at playback. Platform crates duplicate cpal. |

Decision: use cpal on the desktop. On Android, use the host's `AudioRecord` and pass
PCM to Rust, unless the Android build already ships cpal for other reasons. This is
to be confirmed in the Phase 3 spike.

Argentum's rule is that a new dependency must be maintained and AGPL-compatible
(see [SECURITY.md](../../SECURITY.md) and `deny.toml`). cpal, whisper-rs and
whisper.cpp fit the allow-list below. Each still needs a `cargo deny` run when it is
added.

### 4.2 Format and pipeline

- Engines want 16 kHz, mono, 32-bit float PCM. Capture at the device's native rate
  in its native format, then resample and mix down once, in a small, allocation-free
  stage on a worker thread. The callback only copies into a ring buffer.
- A ring buffer of about two seconds protects against worker stalls. If it
  overflows, the clip is marked as damaged, the user sees a notice, and the
  transcript is not used silently.
- Hard limits: a clip is at most 120 seconds by default (owner setting, range 10 to
  300 seconds). When the limit is reached, recording stops and the clip is
  transcribed, with a notice.
- Level meter: RMS of each 50 ms block, converted to dBFS and mapped to 0 to 1 for
  the UI. The meter reads from the same buffer, so it costs no extra capture.

### 4.3 Clip handling

- Audio is kept in memory only, for the clip. It is dropped after transcription,
  after a cancel, and when the app closes.
- No audio file is written. A debug "keep last clip" option is not offered in
  phase 1. If it is added later, it needs its own switch, a visible path and a note
  in SECURITY.md.
- Nothing goes into the session database, the event log, the Requests view, the
  trajectory or an export. The saved message holds the transcript the user accepted,
  like any typed text.

## 5. Transcription engines

### 5.1 Local engine (default): whisper.cpp

- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) is MIT-licensed. Its
  [model table](https://huggingface.co/ggerganov/whisper.cpp/blob/main/README.md)
  lists unquantized model files at roughly:

  | Model | File size (unquantized) | Notes |
  | --- | --- | --- |
  | tiny | 75 MiB | Fast, weakest accuracy. Good for the first milestone and for CPU-only machines |
  | small | 466 MiB | Reasonable default for English and most major languages |
  | medium | 1.5 GiB | Better accuracy, slow on CPU |
  | large-v3-turbo | 1.5 GiB | Large-model quality with fewer decoder layers |
  | large-v3 | 2.9 GiB | Best accuracy, heavy on CPU and memory |

  Quantized files are smaller. The same table lists `large-v3-turbo-q5_0` at about
  547 MiB and `large-v3-q5_0` at about 1.1 GiB. Quantized models trade a little
  accuracy for size. Measure the accuracy loss on our fixtures before choosing one.
- Memory: the README's rough runtime figures differ between versions of the page.
  Treat any RAM number as a placeholder until measured on Argentum's own hardware
  tiers. Phase 1 measures tiny, base and small on a Windows x64 machine and on an
  Android arm64 device.
- Rust binding: [whisper-rs](https://github.com/tazz4843/whisper-rs) is released
  under the Unlicense (public domain), per its docs.rs and lib.rs pages. Its FFI
  crate, `whisper-rs-sys`, builds whisper.cpp from source. Its own license was not
  confirmed in this research and must be checked before use (open item, section 14).
- Overlap with existing code: `crates/argentum-android-inference` already depends
  on `llama-cpp-2`, which bundles ggml. whisper.cpp also bundles ggml. Two ggml
  copies in one Android binary can clash in symbols or versions. The Phase 3 spike
  must check this first (open question, section 14).
- Engine feature: `voice-whisper`, off by default, as `llama-engine` is today. A
  build without it shows the button as unavailable with the reason, and does not
  include the C++ code.
- Languages: whisper's multilingual models cover many languages. The English-only
  `.en` variants are smaller and slightly more accurate for English. The app offers
  "automatic" (detect) or one language chosen in settings.

### 5.2 Other local engines considered

| Engine | License (as found) | Fit | Status |
| --- | --- | --- | --- |
| [Moonshine](https://github.com/usefulsensors/moonshine) | MIT for the original models, per the Hugging Face model cards and the repository | Small, fast on short clips; English focus for the original models | The newer Moonshine Streaming checkpoints ([moonshine-ai on Hugging Face](https://huggingface.co/moonshine-ai/moonshine-streaming-tiny)) did not show a license in the cards checked. Not chosen until verified. Good candidate for streaming later. |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) | Apache-2.0 per several package listings. Its LICENSE file was not opened in this research | Streaming and non-streaming ASR and VAD; many model families | Each model has its own license, and the project's own notes say so. Rust has no first-party crate; a community crate (`sherpa-rs`) exists. Candidate for Phase 5 streaming. |
| [Vosk](https://github.com/alphacep/vosk-api) | Apache-2.0 toolkit per several listings | Offline, Kaldi-based, small models, runs on Android | Model licenses were not confirmed. Older accuracy than Whisper for most languages. Fallback if whisper is too large for low-end Android. |
| [Silero VAD](https://github.com/snakers4/silero-vad) | MIT, per the `silero` crate's documentation and the model's notice | Voice activity detection | Recommended for phase 5 endpointing. Not needed for hold-to-talk. |

Decision for phase 1: whisper.cpp with a small model. Keep the engine trait narrow
so that sherpa-onnx or Moonshine can be added later without touching the UI.

### 5.3 Remote engines

Two kinds of provider can offer transcription:

1. **OpenAI-compatible transcription.** `POST /v1/audio/transcriptions` with a
   multipart audio file. OpenAI documents models `gpt-4o-transcribe`,
   `gpt-4o-mini-transcribe` and `whisper-1`, with `whisper-1` limited to 25 MiB and
   without streaming ([OpenAI speech to text guide](https://developers.openai.com/docs/guides/speech-to-text),
   [API reference](https://developers.openai.com/docs/api-reference/audio/createTranscription)).
   Pricing on the model pages was reported as $2.50 per million input tokens for
   `gpt-4o-transcribe`, and a third-party listing gives $0.006 per audio minute.
   Prices change, so the implementation must read the live page, not this document.
   A search result also reported that `whisper-1` and the `gpt-4o` transcribe models
   are scheduled for shutdown on 26 February 2027. This conflicts with the model
   pages and must be checked before the remote engine is built.
   - Argentum's OpenAI chat route currently refuses audio models (the test that
     checks `whisper-1` is refused in `crates/argentum-providers`). A transcription
     route would be a separate adapter, not the chat path.
   - Any OpenAI-compatible server the user runs (for example a self-hosted
     faster-whisper server) can expose the same route. The setting is an address
     the user types, like the custom server in Providers.
2. **Mistral Voxtral.** Mistral's Voxtral Realtime has open weights under Apache-2.0
   and an API. Its announced price was $0.006 per audio minute, and a separate
   batch model was listed at $0.003. The pricing page and the announcement did not
   agree, so the live page must be checked before the price is shown to a user
   ([Mistral announcement](https://mistral.ai/news/voxtral-transcribe-2),
   [Mistral API pricing](https://mistral.ai/pricing/api/)).

Remote rules (apply to every remote engine):

- Off by default. Turning it on is a voice setting, not a provider change.
- The host is the address the user set for that engine, the same host as its
  provider or a host the user typed. Argentum does not pick a host for the user.
- First use per host asks, with the host shown in full, and the approval covers that
  host only. Later use of the same host does not ask again unless the user removes
  the approval. This follows the rule that network use needs an owner grant bound to
  one host, as in [AGENT_MODULES.md](../AGENT_MODULES.md). Owner decision in
  section 14 is whether the grant should be per session or persistent.
- The key comes from the credential store, the same as the provider's key. It is
  sent only to its own address.
- The request carries only the clip, the model name and the language. No project
  name, path, session id, prior messages or device details.
- Failure is shown, and nothing is retried against a different host.
- Argentum does not fall back from a local engine to a remote one, or the reverse,
  without the user choosing it.

### 5.4 Engine choice

| Setting | Default | Meaning |
| --- | --- | --- |
| Engine | Local (whisper.cpp) | Local, or the remote engine the user set up |
| Local model | `small` (desktop), `tiny` or `base` (Android, see 9) | Model file, downloaded only on request |
| Language | Automatic | Automatic, or one language |
| Clip limit | 120 s | Range 10 to 300 s |
| Activation | Hold key | Hold key, or toggle (press to start, press to stop) |

## 6. Transcribe on stop, then streaming

### 6.1 Phase 1: transcribe on stop

1. The user starts recording (button press or key down).
2. Capture runs. The meter shows the level.
3. The user stops (key up, button press, or the clip limit).
4. The clip is transcribed as one request to the engine, off the UI thread.
5. The transcript is placed in the composer as text the user can edit. The caret
   goes to the end of the inserted text. Nothing is sent.

Why first: it is simple, the accuracy is that of the full model, and it needs no
partial-text logic. A short clip with the `small` model on a desktop CPU should
return in a few seconds. This must be measured, not assumed.

### 6.2 Phase 5: streaming partial text

- The engine works on a sliding window of the clip, using whisper.cpp's stream
  approach or a streaming engine, and returns partial text several times a second.
- Partial text is shown in a separate, visibly tentative line under the composer,
  not in the draft. Only the final text is written into the draft. The user can
  still stop and discard.
- Endpointing uses Silero VAD: a pause of about 800 ms after speech ends the clip in
  toggle mode. Hold mode ignores endpointing.
- Streaming adds CPU load for the whole clip. It is off until measured on the
  low-end tier.

## 7. User interface

### 7.1 Placement

- Composer: a microphone button beside the Attach button and the Send button. It
  is visible when the module is on. When the module is off, it is hidden. (Compare
  Attach, which shows a hint when its module is off. Voice should follow the Attach
  pattern: visible, with a one-line explanation, so people learn where to turn it
  on. Owner decision, section 14.)
- Keyboard: a shortcut to start and stop, default proposed as holding `Ctrl+Shift+Space`
  on the desktop. The key is configurable. Holding a key needs a release event the OS
  gives reliably on desktop. Android has no physical-key hold; the button is the
  path there.
- The status line under the composer shows the current state in words.

### 7.2 States

| State | Shown as | Notes |
| --- | --- | --- |
| Idle | Mic icon, label "Voice input" | Tooltip gives the shortcut |
| Starting | Mic icon with a spinner ring, "Starting microphone" | Shown until the first samples arrive, up to 1 s. A failure goes to Error |
| Listening | Red dot, "Listening, 12 s", level meter with bars and a numeric dBFS readout, Stop button | The red dot and the word "Listening" are shown in text, not color alone |
| Transcribing | "Transcribing" with a progress line, Cancel | Cancel discards the clip |
| Ready | Transcript in the composer, selected, with a notice "Transcript added. Not sent." | The user edits, then sends |
| Error | Short reason and the next step, such as "Microphone access is off. Open Windows settings" | Never a raw error code. Retry button |
| Remote approval | Host shown in full, Approve once or Cancel | Shown before the first remote clip only |

The clip limit and a damaged clip show as notices in the same place, using the
existing notice rule (under the header, not over the composer), as in the 0.1.5
notes.

### 7.3 Accessibility

- Every state change is announced once to the screen reader through the live
  region the composer already uses for notices. Level updates are not announced;
  they are visual only, and the readout is updated at most once a second for a
  screen reader that is reading it.
- Each control is reachable by keyboard and named (Start voice input, Stop voice
  input). Focus stays in the composer after a transcript is inserted.
- Contrast meets WCAG 2.1 AA in every theme (the target in ROADMAP 0.2.0). The
  level meter uses a pattern or label, not color alone.
- Reduced motion turns off the spinner ring and the pulsing dot, and keeps static
  icons.
- Hold-to-talk is hard for some users, so toggle mode is always available and the
  button is always a single press.
- The transcript is text, so a screen reader reads it like typed text.

### 7.4 Mic-live indicator

While the microphone is capturing, the desktop shows:

- the red dot and "Listening" in the composer, as above;
- a status bar item (desktop status bar module, when on) with the same state;
- on Windows, the system's own microphone indicator also shows.

The indicator is shown for the whole capture, including the clip limit countdown,
and goes away when capture stops, even on error. A test asserts this (section 12).

## 8. Privacy and security

### 8.1 Rules

- **Local by default.** With the default engine, audio is processed on the device
  and no network call is made for voice. A test asserts that the voice path opens
  no socket when the engine is local.
- **Remote only by choice.** See 5.3. The audio goes only to the host the user
  approved.
- **Nothing kept.** No audio file, no audio in the database, no audio in logs,
  events, exports, crash files or diagnostics. Transcripts follow the same rules as
  typed text: they are in the session when the user sends them, and nowhere else.
- **No telemetry.** Voice adds no analytics, usage counters or model-quality
  reports. This follows the no-telemetry rule in SECURITY.md.
- **No authority from speech.** Spoken words are typed input. They cannot approve,
  change a setting, turn on a module or change a permission. The approval prompt is
  not voice-controllable.
- **Remote clients cannot record the host.** A JSONL client, a paired device or a
  remote session cannot start capture on the host machine. Capture starts only from
  the local UI or the local CLI, as for Full Access.
- **Models are downloaded with a pinned checksum,** like the local model add-on:
  pinned size, pinned SHA-256 from the publisher's own listing, and a download only
  after the user asks. The add-on code in `crates/argentum-update` is the pattern to
  reuse. Whisper model files are published on Hugging Face without a publisher
  signature (as the local add-on notes for GGUF files), so the checksum is the only
  check, and the Review text says so.

### 8.2 Threats considered

| Threat | Mitigation |
| --- | --- |
| Audio captured without the user's knowledge | Capture runs only on press or key hold, with the indicator shown; no wake word; clip limit |
| Audio sent to a remote host silently | Off by default; host shown and approved; checked by test |
| Audio retained on disk | No file write; memory dropped after transcription; test checks no file under the data folder |
| A model file swapped on disk | SHA-256 checked on download and on load; mismatched files refused |
| A malicious transcript instructing the agent | Transcript is user text, shown and editable before send. Same trust as typed text; the agent's rules and approvals still apply |
| Engine crash on malformed audio | Engine runs in the app process with bounded input (clip limit, sample-rate check). Phase 3 spike decides whether to isolate it in a child process, as the local model runs today |
| Native code in the process | Binding crates are third-party native code. Gate behind `voice-whisper`; review under `cargo deny`; CodeQL and Clippy on the Rust side |
| Live mic in the background on Android | Capture stops when the app leaves the foreground, unless a clip is being finished; the OS mic indicator shows |

### 8.3 Settings and keys

- Remote engine keys go to the system credential store, like provider keys. They
  are cleared from fields after saving, as the provider flow does.
- Voice settings are plain values and never include audio or transcripts.

### 8.4 Paired devices

A paired phone captures on its own microphone and uses its own engine. Its
transcript arrives at the desktop as the same text a typed message would be, through
the existing pairing channel. The desktop never starts the phone's microphone.
This is not in the first releases.

## 9. Android details

- Permission: `RECORD_AUDIO` requested by the host Activity the first time the user
  presses the button. A denial shows the reason in the composer and offers the
  system settings page. A "don't ask again" denial is detected and shown as
  "Open app settings".
- Capture: `AudioRecord` at 16 kHz mono PCM16, passed through JNI in fixed-size
  blocks. The Rust side converts to f32 and checks block sizes. Preferred over cpal
  because the permission and the app lifecycle are already handled in the host.
- Lifecycle: capture stops when the Activity pauses or the app goes to the
  background. A clip in progress is finished and transcribed if the user is still in
  the app; otherwise it is discarded with a notice.
- Engine: whisper.cpp built for `arm64-v8a` as a native library. Model files live in
  the app's data area, not shared storage ("All files access" stays off, as now).
  Default model `tiny` or `base`, chosen by a measured speed test on the device.
- Emulator CI: the Android emulator provides a virtual microphone. The permission is
  granted in the test with `adb shell pm grant`. The test checks that a fixture clip,
  played through the fake source, yields the expected transcript. Real device
  checks stay manual until a device is in the lab.
- Back button: Back closes the recording first, as it closes menus, under the
  Android Back rules added in 0.1.5.

## 10. CLI and desktop parity

The rule in the owner's notes is that features land in the CLI and the desktop app
together. Voice follows it:

### 10.1 Desktop

The composer button, the shortcut, the states and the settings above.

### 10.2 Shared core

A `voice` crate (name to be chosen) holds: the audio source trait, the resampler, the
clip buffer, the level meter, the engine trait, the whisper and remote engines behind
features, and the state machine. The UI and the CLI call the same code. This is the
part that is tested most.

### 10.3 CLI

- `argentum chat` gets `/voice`: start capture, stop on Enter (or Ctrl+C cancels),
  show the transcript on the input line for editing, then Enter sends it as usual.
- The CLI shows the same states as text, with the level as a bar of characters, and
  the same mic-live line.
- `argentum run` takes no voice input. A headless run has no one to speak.
- Both the CLI and the desktop check the same settings and the same remote approvals.
  The remote approval in the CLI is a typed prompt, not a button.

## 11. Module system

### 11.1 Placement

Voice input is an interface capability with a small agent-free engine. It fits
the interface module model in [UI_MODULES.md](../UI_MODULES.md):

| Question | Answer |
| --- | --- |
| Does the agent use it? | No. The agent gets no voice tool. A model can never start or read capture |
| Is it an interface module? | Yes. Module id `voice-input`, region Composer, plus a status-bar item |
| Its switch | A harness capability, `module.voice-input`, off by default. Turning it on needs local owner authority, as for other modules |
| Its authority | Microphone capture is a new capability, `voice.capture`, granted by the same local switch. It needs no approval per clip, because the user presses the button. Remote engines add a host grant, as in 5.3 |
| Settings | Owner settings stored per installation (`UiPreferences` style for the shortcut and display); module settings per project for engine and model |
| Modules screen | Listed with its requirements: the microphone and the engine, with model size and whether it sends audio off the device |

The module is not an agent module, so it does not appear in
[AGENT_MODULES.md](../AGENT_MODULES.md)'s table. The Modules screen design in
[MODULE_CATEGORIES.md](MODULE_CATEGORIES.md) would place it in a "Input" category
with the Attach button's images module. Owner decision whether to merge it with
`images` (section 14).

### 11.2 Permission model

- The module can be on while the engine is not installed. The button then shows
  "Voice engine not installed" and links to Settings, as the local model add-on does.
- A remote engine that is on while its host is unapproved asks on first use. It never
  falls back to the local engine silently.
- A profile that sets Observe (no network, as in AGENT_MODULES) disables remote
  engines. Local voice follows the microphone permission only and is not tied to
  network.

## 12. Testing strategy without a microphone

Tests never need a real device or network.

| Layer | How it is tested |
| --- | --- |
| Audio source | A fake `AudioSource` that replays recorded PCM (WAV fixtures, 16 kHz mono, checked into the tests folder with their own provenance note). Tests cover format conversion, sample-rate handling, overflow marking and the clip limit |
| Level meter | Known sine and silence fixtures; expected dBFS within a tolerance |
| Engine | A fake `Transcriber` that returns fixed text for each fixture. Whisper is tested in a separate, feature-gated test that uses the `tiny` model and a short English fixture, run only in a job that has the model cached |
| State machine | Pure reducer: events in, state out. Tests walk every transition, including cancel during transcription, error during start, clip limit, and remote approval denied |
| Indicator | Tests assert that the mic-live state is true exactly between capture start and stop, including on error paths |
| Privacy | Tests assert: no file written under the data folder; no socket opened with a local engine; no audio field in events or exports; a remote call carries only the clip, model and language (checked against a fake local server on 127.0.0.1) |
| UI | The `ui_snapshot` example renders each state to PNG with the software renderer, as the UI already does for shell states. Human review of contrast and layout, zoomed at several scales (per the UI attention rule). No test brings a window to the front or takes focus |
| Android | Emulator test with the virtual microphone and a fixture (section 9) |
| Accessibility | A checklist in the PR for keyboard path, labels and live-region announcements; a screen reader pass on Windows before release |

Checks that do not run here: no build of the Rust workspace was run for this
document. The checks listed above are what a later implementation PR must run, per
CONTRIBUTING.md. Builds go through the build gate in the owner's setup, with target
directories outside C:.

## 13. Phased plan

### Phase 0: this design

Owner review of this document and the open questions in section 14.

### Phase 1: smallest useful path (Windows, local, transcribe on stop)

Scope:

- `voice` crate with the fake source, WAV replay, resampler, clip buffer and state
  machine, with tests.
- cpal capture on Windows x64.
- whisper.cpp through a binding, behind `voice-whisper`, with `tiny` and `small`
  models, added through a pinned-checksum download like the local model add-on.
- Composer button and status line, with states from 7.2. Toggle mode first; hold
  key later in this phase if time allows.
- Settings: engine (local only), model, language, clip limit.
- Privacy tests from section 12.

Out of scope for phase 1: remote engines, streaming, Android, Linux, macOS, CLI.

Done means: on Windows with a microphone, press, speak one sentence, stop, and the
transcript appears in the composer, not sent, with the states and indicator shown;
the test suite passes; a model-less build shows the button as unavailable.

### Phase 2: Linux, macOS and the CLI

- cpal on Linux and macOS, with the Info.plist key and the bundle changes for the
  macOS app.
- `/voice` in `argentum chat`.
- Release files: confirm the engine is in the Linux and macOS downloads or add-on,
  per the release process.

### Phase 3: Android

- Spike: `AudioRecord` over JNI, and whisper.cpp next to llama-cpp-2 in one build
  (check for duplicate ggml symbols). Measure `tiny` and `base` speed on one arm64
  device.
- Permission flow, lifecycle rules and emulator test (section 9).
- Decide whether to isolate the engine in a child process on Android.

### Phase 4: remote engines

- OpenAI-compatible transcription adapter, with the first-use host approval and the
  checks in 5.3. Read the live pricing and the shutdown notice before building.
- Mistral Voxtral adapter if the owner wants it.

### Phase 5: streaming and endpointing

- Streaming partial text, Silero VAD endpointing, toggle with pause detection.
- Engine evaluation: whisper.cpp streaming against sherpa-onnx and Moonshine on our
  fixtures, with accuracy, latency and CPU numbers in the PR.

Each phase is one or more PRs into `development`, with the checks in CONTRIBUTING.md.
No phase is merged without its tests.

## 14. Open questions for the owner

1. **Release target.** ROADMAP places voice under "Inputs" in the 0.1.x line. Should
   phase 1 ship in 0.1.x as an off-by-default module, or wait for 0.2.0?
2. **Default model.** `small` on desktop makes the download about 466 MiB; `tiny` is
   75 MiB but weaker. Is a one-time download of that size acceptable for an optional
   module?
3. **Where the model comes from.** Use the local model add-on pattern (pinned,
   Settings > Providers), or a separate "Voice engine" add-on? The add-on pattern is
   proven; a separate entry keeps voice out of the provider page.
4. **Remote engines in 0.x.** Allowed at all? If yes, should the host approval last
   for the session or until removed?
5. **Shortcut.** Is `Ctrl+Shift+Space` acceptable, or should it be a plain key? Any
   key held for a long time can clash with a screen reader or game overlay.
6. **Module placement.** Own module `voice-input`, or part of an "Input" category with
   `images`?
7. **Languages.** Automatic detection by default, or a fixed language list? Detection
   costs accuracy on short clips.
8. **Android engine.** Accept whisper.cpp as a second native engine next to llama.cpp
   in the app (size and build time), or evaluate Vosk or Moonshine first for Android
   only?
9. **Attach-style hint.** When the module is off, show the mic button with an
   explanation (as Attach does), or hide it?
10. **Keep last clip.** Ever offer a debug option to keep audio? Recommendation: no.

## 15. Sources and verification

Read on 2026-12-17 through search results, not by opening every page. Items marked
"verify" must be checked on the primary page before the phase that uses them.

- cpal license (Apache-2.0) and Android AAudio requirement (API 26 in cpal 0.18.2):
  [cpal on GitHub](https://github.com/RustAudio/cpal),
  [cpal docs.rs source](https://docs.rs/crate/cpal/latest/source/README.md),
  [cpal 0.18.2 docs](https://docs.rs/crate/cpal/0.18.2). Verify the LICENSE file.
- Android `RECORD_AUDIO` and `AudioRecord`:
  [MediaRecorder guide](https://developer.android.com/media/platform/mediarecorder),
  [AudioRecord reference](https://developer.android.com/reference/android/media/AudioRecord).
- macOS microphone key:
  [NSMicrophoneUsageDescription](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription).
  Verify the request flow in Apple's "Requesting Authorization for Media Capture on
  macOS" article.
- whisper.cpp license (MIT) and model sizes:
  [whisper.cpp](https://github.com/ggml-org/whisper.cpp),
  [model table on Hugging Face](https://huggingface.co/ggerganov/whisper.cpp/blob/main/README.md).
  Verify current sizes and RAM on the models page.
- whisper-rs license (Unlicense): [whisper-rs](https://github.com/tazz4843/whisper-rs),
  [docs.rs](https://docs.rs/crate/whisper-rs/latest). Verify `whisper-rs-sys` license
  (not confirmed here).
- OpenAI transcription:
  [speech to text guide](https://developers.openai.com/docs/guides/speech-to-text),
  [createTranscription reference](https://developers.openai.com/docs/api-reference/audio/createTranscription),
  [gpt-4o-transcribe model page](https://developers.openai.com/api/docs/models/gpt-4o-transcribe).
  Verify the shutdown notice and prices on the live pages.
- Mistral Voxtral:
  [Voxtral Transcribe 2 announcement](https://mistral.ai/news/voxtral-transcribe-2),
  [Mistral API pricing](https://mistral.ai/pricing/api/). Verify the price, which
  the search results gave two ways.
- sherpa-onnx (Apache-2.0 per package listings, LICENSE not opened):
  [repository](https://github.com/k2-fsa/sherpa-onnx). Verify LICENSE and each
  model's license.
- Vosk (Apache-2.0 toolkit per listings): [repository](https://github.com/alphacep/vosk-api).
  Verify model licenses on the models page.
- Moonshine (MIT for the original models per model cards):
  [repository](https://github.com/usefulsensors/moonshine). Streaming checkpoint
  licenses not confirmed.
- Silero VAD (MIT per the `silero` crate's documentation):
  [repository](https://github.com/snakers4/silero-vad).

Allowed licenses are in [deny.toml](../../deny.toml). Each new crate is checked by
`cargo deny` when it is added.
