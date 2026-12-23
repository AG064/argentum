<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Computer use pilot

Status: design proposal. No code changes. Written 2026-12-17 against
`development` at 0.1.6. It answers the "Computer use" item in
[ROADMAP.md](../../ROADMAP.md) under "Planned for future builds".

Since 0.1.9 a first part is built, and the owner decided two points differently
from this proposal. [WINDOWS_APPLICATION_CONTROL.md](../WINDOWS_APPLICATION_CONTROL.md)
says how it works now:

- **Several steps in one call.** `desktop_run` carries out up to 32 steps and stops
  at the first that cannot be done. This proposal asked for one action at a time.
- **Approval follows the overall setting.** Full Access, Developer and a Custom set
  the owner made also cover computer use. Other profiles ask, with a notice first. This proposal kept an
  approval for every action.

- **Clicks.** A step can click a control, a point, or text that was read from a
  picture of the window on this computer. Drag, tiers for each application, the
  overlay and the virtual machine are not built.

Read first: [AGENTS.md](../../AGENTS.md), [SECURITY.md](../../SECURITY.md),
[WINDOWS_APPLICATION_CONTROL.md](../WINDOWS_APPLICATION_CONTROL.md),
[AGENT_MODULES.md](../AGENT_MODULES.md), [EXTENSIONS_BROWSER.md](../EXTENSIONS_BROWSER.md).
This document changes none of their rules. Where it touches them, it says so.

Plain terms used below:

- **Observe**: read the screen (a picture of a window) and its accessibility
  tree (the list of named controls that Windows exposes), without sending input.
- **Act**: send input (a semantic control action, a key, or a pointer event).
- **Grant**: the owner's permission for one application, at one tier, recorded
  in the workspace policy.

## 1. Problem and goals

Argentum can already work inside a few Windows applications through UI
Automation, but only through a narrow path: the agent works on one application
that Argentum launched, through named controls, with no pointer input. Many
real tasks need the whole desktop: a form in an installer, a settings page
with no automation support, a file dialog, a legacy tool, or a sequence that
crosses two applications. Those tasks are out of reach today.

The pilot adds a **computer use** capability: the agent looks at the screen and
acts on it, to finish a task in desktop apps, under explicit owner control.

Goals for the pilot:

1. Finish simple, multi-step tasks in named Windows applications (for example,
   fill a form in one app and copy a value into another).
2. Every action the agent takes is visible before and after it happens, can be
   stopped at once, and is written to a log the owner can read.
3. The owner decides, per application and per tier of power, what the agent may
   do. The persisted workspace policy decides. Nothing the model writes, reads on
   screen or receives from a tool can widen a grant.
4. The agent does not take focus from the owner without warning. A separate mode
   runs work in a virtual machine so the owner's own desktop is untouched.
5. Measured quality. The owner's stated bar is "on the level of, and better than"
   OpenAI's computer use product. That is a target to measure, not a claim this
   design can make. Section 13 sets the measures.

Non-goals for the pilot:

- No unattended operation. A run needs a person at the machine who can stop it.
- No financial actions, no password entry, no security-control changes, no
  installing software, no changes to Argentum's own settings or permissions.
- No Linux or macOS support in the pilot. Section 5 notes the path.
- No hidden or background use of the owner's real session.
- No general "Full Access" mode for computer use. Full Access, as it exists for
  files and commands, does not extend to this capability.

## 2. What already exists in the repository

Argentum Genesis is the `argentum` command-line agent in `crates/argentum-cli`.
The desktop app and the CLI share the same crates. (There is no crate named
`argentum-genesis*`; the names used in the request map to the crates below.)

| Area | Where | What it does today |
| --- | --- | --- |
| Windows desktop control | `crates/argentum-extensions/src/desktop.rs` | UI Automation for window listing, tree inspection, `Invoke` and `SelectionItem`, `ValuePattern` text writes, `SendInput` key chords to a foreground window, and `PrintWindow` capture of one window. Uses the `windows` crate with `Win32_UI_Accessibility`, `Win32_UI_Input_KeyboardAndMouse` and `Win32_Storage_Xps` features. Gated by the `desktop-control` feature. |
| Desktop identities | `crates/argentum-domain/src/desktop.rs` | Data-only identities for windows and controls (handle, process, title, class, bounds, control name, type, automation id). Each action re-checks the live window against them. |
| CLI commands | `crates/argentum-cli/src/main.rs` | `argentum desktop list`, `inspect`, `screenshot`, `invoke`, `type`, `keys`, each with `--confirm HWND` and `--dry-run`. |
| Model tools | `crates/argentum-tools/src/lib.rs` | `desktop_launch`, `desktop_observe`, `desktop_action`, `desktop_screenshot`, `desktop_close`, all behind the same feature and the extension gate. |
| Harness capability | `crates/argentum-harness/src/lib.rs` | `desktop.control` is listed as a Tool capability, off until configured, Windows only, with `approval.write`. Agent modules use one switch each. |
| Platform layer | `crates/argentum-platform` | Already depends on `windows` with `Win32_Graphics_Dxgi`. Current use of DXGI is not described in the docs and should be confirmed before reuse. |
| Approvals and policy | `crates/argentum-security`, `docs/AGENT_MODULES.md` | Project policy and permission profiles decide what runs. Approval records exact actions. |
| Process limits | `crates/argentum-execution` | Job objects on Windows for child processes. Not a sandbox for input injection. |
| Images in messages | `docs/AGENT_MODULES.md`, `SECURITY.md` | Picture input goes only to the chosen provider with that message. Per `WINDOWS_APPLICATION_CONTROL.md`, image input for desktop observations works only on the ChatGPT route today. |

What the existing desktop control already gets right, and the pilot keeps:

- Every action needs an approval, in every permission profile, and the approval
  is for the exact window and control.
- Each action looks the target up again and fails if its name, type, position,
  process or title changed.
- Password fields are rejected for actions and screenshots, and their values
  are never read.
- Text and key chords are bounded, and `Ctrl+Shift+Esc`, `Ctrl+Alt+Delete`,
  `Alt+F4`, `Alt+Tab`, the Windows key and the clipboard shortcuts are blocked.
- The agent never brings a window forward.
- A status window with Stop and Resume pauses the run when it sees real keyboard
  or mouse input from the owner.

What it does not do, and the pilot must add:

- No pointer input at all, so no drag, no click at a coordinate, no canvas, and
  no controls that expose no UI Automation patterns.
- Capture is one window at a time through `PrintWindow`. It cannot show the
  whole desktop or a window that is covered, and it can return a blank image for
  some GPU-rendered windows.
- Observation of the whole screen is not available, so the agent cannot see a
  dialog that opens outside the granted window.
- No per-application grant tiers. Access is per run, from an application that
  Argentum launched.

## 3. Platform capabilities (per operating system)

### 3.1 Windows (pilot target)

Screen capture, in order of preference for the pilot:

1. **Windows Graphics Capture (WGC)** for one window or one monitor. It is the
   supported modern capture API and handles GPU-rendered content. Windows 11
   shows a capture border by default. The owner should be told that it appears.
   Reuse candidate: the `windows-capture` crate (MIT per its docs.rs pages for
   1.x; check the 2.x LICENSE before pinning it). Or call WGC directly through the
   `windows` crate, which the repo already uses.
2. **`PrintWindow`** for one window, which the repo already uses. Keep it as the
   fallback for old window classes. Do not rely on it for the whole screen.
3. **DXGI Desktop Duplication** for the whole monitor. Reserved for a later phase.
   It needs care with protected content and multi-GPU machines.

Input injection:

- **`SendInput`** for keyboard and pointer events. It goes to whatever window has
  focus. The pilot must therefore verify the granted window is the foreground
  window immediately before each keystroke or pointer event, and pause if not.
- **UI Automation patterns** (`Invoke`, `Value`, `SelectionItem`, `ExpandCollapse`,
  `Toggle`, `Scroll`) for controls that expose them. These do not move the
  pointer and do not depend on focus. They are preferred whenever they exist.
- **`ElementFromPoint`** (UI Automation) to find the control under a point. Its
  documented caveat applies: a point inside a control's rectangle may still miss
  the clickable part, and the element can vanish during the call. Handle both.

Elevation: an elevated application cannot receive `SendInput` from a
non-elevated process (UIPI). Keep the existing rule: refuse elevated targets
unless Argentum itself runs elevated, and do not offer to elevate.

Secure desktop (UAC prompt, lock screen): not reachable. Refuse it.

### 3.2 Linux (later phase)

- Accessibility tree: AT-SPI2 over D-Bus. The C reference implementation
  (`at-spi2-core`) is LGPL-2.x. The Rust `atspi` crate is Apache-2.0 or MIT, so it
  is the candidate. The LGPL code must not be linked, since `deny.toml` allows
  no LGPL license. Confirm the crate does not pull in LGPL code at runtime.
- Capture: PipeWire screen cast through the desktop portal, which asks the user
  to choose what is shared. Good for consent. X11 is simpler but has no
  isolation.
- Input: the portal input APIs (Wayland) or XTEST (X11). Wayland restricts
  injection by design, so the portal path must be used.

### 3.3 macOS (later phase)

- Accessibility tree: the AX API (`AXUIElement`). Needs the user to grant
  Accessibility and Screen Recording in System Settings. Argentum cannot grant
  these itself, and the design must say so.
- Capture: ScreenCaptureKit. Input: `CGEventPost`.

## 4. Open-source review and reuse

Licenses below come from primary repositories or package pages seen during this
review. Each one must be checked against the LICENSE file in the repository at
the version the project pins, before any code is copied or a dependency added.
The rule in `SECURITY.md` applies: a new dependency must be permissively or
AGPL-compatibly licensed, and `deny.toml` lists the allowed licenses. Note that
`deny.toml` does not allow LGPL, GPL-2 or proprietary licenses.

| Project or crate | License (as found) | Role | Verdict |
| --- | --- | --- | --- |
| [microsoft/UFO](https://github.com/microsoft/UFO) and [UFO²](https://arxiv.org/html/2504.14603v2) | MIT | Windows GUI agent. Uses UI Automation with screenshots, and a hybrid of control and vision detection in UFO². | Reference for the architecture and the control-selection pipeline. Its Python code is not reused. Copy nothing without checking the license text in the pinned commit. |
| [anthropics/claude-quickstarts](https://github.com/anthropics/claude-quickstarts) (computer-use demo) | MIT per the repository README; the `computer-use-demo` folder's own LICENSE still needs to be read | Reference loop for the provider computer tool, with a virtual display in a container. | Reference for the action loop and the sandboxing of a demo display. Reuse only after reading the folder's LICENSE. |
| [microsoft/OmniParser](https://github.com/microsoft/OmniParser) and [omniparser-v2.0](https://huggingface.co/microsoft/omniparser-v2.0) | Code MIT. The original `icon_detect` weights are AGPL-3.0 (derived from YOLOv8). A later `icon_detect_v3` is MIT (derived from YOLOv9). Caption models are MIT. | Screen parser: finds clickable icons and labels them, for a vision model with no accessibility tree. | Use only the MIT detector and caption models, and check each model folder's LICENSE. Avoid the AGPL weights in a shipped build, since their network terms would reach the app. Model weights are data, so check them separately from code. |
| [AccessKit](https://github.com/AccessKit/accesskit) (`accesskit_windows`) | Apache-2.0 or MIT | Rust UI Automation provider. Built for apps that expose their own tree to assistive tech. | Not for controlling other apps. Useful later if Argentum's own UI needs to expose a tree to UIA, so the agent can read it. |
| [atspi](https://docs.rs/crate/atspi/latest) (Rust crate) | Apache-2.0 or MIT | AT-SPI2 client over D-Bus, pure Rust. | Candidate for the Linux phase. Not needed for the Windows pilot. |
| [windows-capture](https://github.com/NiiightmareXD/windows-capture) | MIT (1.x; confirm for 2.x) | Rust wrapper for WGC and Desktop Duplication. | Candidate for the capture layer. Or write a thin WGC layer on the `windows` crate, which the repo already uses. |
| [windows-rs](https://github.com/microsoft/windows-rs) (`windows`) | Believed MIT OR Apache-2.0; already a workspace dependency, so it already passes `deny.toml` | Win32 and WinRT bindings. | Use it for UIA, WGC, `SendInput` and job objects. No new dependency is needed for the pilot. |
| [FlaUI](https://github.com/FlaUI/FlaUI) | MIT | .NET UI Automation library for test automation. | Reference only. Not reused, since the host is Rust. |
| [pywinauto](https://github.com/pywinauto/pywinauto) | BSD-3-Clause from 0.6.0 (earlier releases were LGPL-2.1) | Python UI Automation library. | Reference for the control-matching rules. Not reused, since the host is Rust. |
| [enigo](https://github.com/enigo-rs/enigo) and similar input crates | Usually MIT | Cross-platform input injection. | Not chosen for the pilot. Raw `SendInput` keeps the foreground checks in one place. Revisit for Linux and macOS. |
| [OSWorld](https://github.com/xlang-ai/OSWorld) | To check before use | Public benchmark of desktop tasks across operating systems. | Candidate for the external measure in section 13. Check its license and whether its tasks can run in a VM. |

Summary of reuse:

- **Reuse now (Windows pilot):** the `windows` crate (already present), the
  existing UI Automation code in `argentum-extensions`, and WGC through either
  `windows` or `windows-capture` after its license is confirmed for the pinned
  version.
- **Reference, do not copy:** UFO and UFO², the Anthropic demo loop, FlaUI,
  pywinauto.
- **Use with care:** OmniParser. Only the MIT detector and caption models, after
  checking each model's own license file.
- **Later:** `atspi` for Linux, AccessKit if Argentum's own UI must expose a tree.

## 5. Perception: accessibility tree and screenshots

The agent should see the same thing the owner sees, and also the structure
behind it. Both are needed:

- **The accessibility tree** gives names, types, states and patterns. It is
  precise, cheap in tokens, and stable across resolutions. It is weak when an
  application exposes little (many games, canvas apps, custom-drawn controls).
- **The screenshot** gives layout, colors, text in images, and what is actually
  drawn. It is expensive and less precise about coordinates.

Pilot rule: each observation carries both, and the agent prefers a tree target
when one exists, falling back to a visual target with a check.

Observation format for the model (per granted window, one observation per step):

- window identity (handle, process name, title, bounds), not the executable path
  unless the owner asks for it;
- the control tree, bounded to 8 levels and 256 elements, each element with a
  short stable reference that is valid only for that observation (as the
  existing desktop control does);
- one screenshot of the granted window at a stated scale, with the scale
  declared. Coordinates the model returns refer to that declared scale, and the
  harness converts them;
- a short list of controls that are read-only or are password fields, so the
  model knows not to try them.

Values of text controls are read only when the owner grants the "read text"
right for that application, since they can contain private data. Password fields
are never read. The existing control-value rule stays the default.

Screenshot policy: a window marked sensitive (section 8.3) is never captured.
Captures are not written to the workspace. They are kept in the session's data
area for the run and deleted with it, unless the owner keeps the log (section 11).

## 6. Models: provider computer tools and a generic loop

Two ways to drive the screen:

**A. Provider-native computer tool.** OpenAI's Responses API has a `computer`
tool. The current OpenAI guide describes this loop: send the task with the tool
enabled, run each action in the returned `actions` list in order, return an
updated screenshot as `computer_call_output`, and repeat until no more
`computer_call` comes back. The listed actions are click, double_click, scroll,
type, wait, keypress, drag, move and screenshot. OpenAI's guide says to run it in
an isolated browser or VM and to keep a person in the loop for high-impact
actions. The older `computer-use-preview` model name appears in the docs, and the
current model names need checking on the live page before use.

Anthropic's computer use tool is versioned (`computer_20250124`,
`computer_20251124`, per the docs). Its enhanced actions include a `zoom` that
inspects a region at higher resolution when text is too small. Search results
also suggest newer models use a different toolset, so the version a model
accepts must be read from the live docs at the time of implementation.

Pros: trained for the action format, better at grounding and at reading the
loop's own history. Cons: tied to one provider and its beta or version names, its
action schema can change, and its cost is per tool call.

**B. Generic screenshot loop for any vision model.** Argentum asks any model with
image input to answer in a fixed action schema (JSON, validated by the harness).
The loop is the same: observe, ask, validate, act, observe. The schema covers the
same actions as A, plus a `done` and an `ask_owner` action.

Pros: works with every vision model Argentum supports, including local ones when
they can read images. Cons: lower grounding quality, the schema is ours to keep
correct, and the harness must do the coordinate conversion.

Pilot decision: build **B first**, because it works with any provider and keeps
the safety layer in one place. Add **A** as a second adapter behind the same
action interface in a later phase, with its own tests. The harness, not the
model, owns the policy, the validation and the log, whichever adapter is used.

Model output rules (both adapters):

- A model action is a request. The harness checks it against the grant, the
  tier, the sensitive-window list and the policy before anything runs.
- An action whose target identity no longer matches the observation is refused,
  not retried silently.
- Actions are one at a time in the pilot. No batches, so each step is observed
  before the next.
- The model's reasoning and text are shown to the owner in the run, as all
  other model output is.

Image input constraint: the pilot needs image input on the provider it uses.
Today that is the ChatGPT route for desktop observations. The design needs the
same image path for any provider that the pilot supports, and must say in the
provider docs which providers accept screenshots.

## 7. Grants: per-application tiers

Each grant is for one application, identified by its executable path, its
SHA-256 and its signer (when signed). A grant is stored in the workspace policy
file, next to the other approvals, and changes only through the owner's action in
the app or the CLI. It is never created by the model or by a document.

Tiers, lowest to highest power:

| Tier | Name | What it allows in that application |
| --- | --- | --- |
| 0 | Observe | Window list, control tree, screenshot. No input. Values are not read unless "read text" is also granted. |
| 1 | Semantic | UI Automation actions only: invoke, select, toggle, expand, set value with bounded text, scroll by pattern. No keys, no pointer. |
| 2 | Keyboard | Tier 1, plus key chords and text typed into the focused control, only while the granted window is the foreground window. Chords from the blocked list stay blocked. |
| 3 | Pointer | Tier 2, plus mouse moves, clicks and scrolls at points inside the granted window, only while it is foreground and the point is on a control the observation named. Drag is not in the pilot. |

- The pilot offers tiers 0 to 2. Tier 3 is designed here and built in a later
  phase, after the pointer path has its own tests and a visible cursor overlay.
- A grant is for one run, one session, or until revoked. Default is one run.
- Each grant shows its tier, its application, and what that tier can do before
  the owner confirms it. The wording follows the same plain style as the
  existing approvals.
- Changing a grant's tier, or the application's hash, removes the grant.
- A grant never covers another application, a dialog opened by the application
  in another process, or the desktop itself. A new window from the same process
  needs a new grant if it has a different identity.

Approval flow: the first action of each class in a run asks. Classes are
observe, semantic, keyboard, pointer, text entry, and save or close. The owner can
set each class to ask every time, ask once per run, or stay blocked. The policy
file holds these settings. A prompt or a document cannot change them.

## 8. Safety model

### 8.1 Authority

- The persisted workspace policy is authoritative. Prompt text, model output,
  tool arguments, on-screen text, window titles and remote content cannot grant
  authority, as stated in `SECURITY.md` and `AGENTS.md`.
- Approval records the exact action, the target identity and the tier. A changed
  command, field or target needs a new approval.
- The computer use capability is off by default. Turning it on is an owner action,
  shown in Settings and the CLI with its permissions first, like other agent
  modules in `AGENT_MODULES.md`.
- Full Access does not extend to computer use. The pilot does not add a mode that
  skips approvals.

### 8.2 Prompt injection from the screen

Screen content is untrusted. A web page, a document, an email or a chat message
can say "click Allow" or "send this to the address below". The design:

- On-screen text is data. It is marked as such in the observation, and the
  system prompt says so.
- Instructions found on screen are shown to the owner in the run, and the agent
  must ask before acting on them. A request to act on something the owner did
  not ask for is refused.
- Links are not followed from the screen by default. Opening a URL is a separate
  action class, and the URL is shown in full before it is used.
- The harness checks the target of every action against the granted identity, so
  a window that changes under the agent (for example, a pop-up that takes the
  same position) fails the check.

### 8.3 Sensitive windows

Default-deny list, checked against process name, window title and window class:

- password managers and their browser extensions' windows;
- banking, payment, tax and identity pages and apps (detected by title patterns
  the owner can extend, and by the password field signal from UI Automation);
- Windows Security, Credential prompts, UAC and the lock screen (not reachable
  anyway; listed so the refusal is clear);
- system settings that change security (firewall, account, encryption, update
  policy);
- terminals and shells, since typing commands is a separate, existing capability
  with its own approval (`argentum-execution`).

A sensitive window is never observed, captured or acted on, and the refusal says
which rule matched. The owner can remove a window from the list only in the
policy file.

### 8.4 Typing secrets and money

- The agent never types a secret it was not given in the run, and never types
  into a password field. Values entered by the owner are not stored in the log.
- The agent never completes a payment, transfer, trade, purchase or
  subscription, and never submits a form that moves money, as `AGENTS.md`
  requires. The harness refuses those submit actions by pattern, and the agent
  must hand the step to the owner.
- Text entry is bounded (the existing 1,024-character limit is kept, and the
  pilot uses 512).

### 8.5 Other limits

- Actions per run have a limit set by the owner, as the desktop campaign limit
  does now (1 to 1,536). Time limits follow the run budgets in `ROADMAP.md`.
- A run stops before the next action if the granted window closes, changes
  identity or loses focus when focus is needed.
- Retries: an action whose result is unknown is not repeated automatically. The
  agent observes first.
- Clipboard: no clipboard reads or writes in the pilot. Copying out of an
  application is a later decision.
- Files: no file access except what the owner's approved tools already allow. A
  save dialog can be operated only with a granted path that the file tools also
  allow.

## 9. Focus, and a separate desktop mode

The owner's rule is clear: the agent must not take focus from the owner
unexpectedly. The pilot has two modes.

### 9.1 Foreground mode (pilot default)

- The agent acts only in a granted window that is already in the foreground, and
  only while no real input from the owner is seen.
- A status window with Stop and Resume stays on top and does not take focus when
  it appears (it is shown without activation).
- If the granted window loses foreground, the run pauses and says so. The agent
  never calls `SetForegroundWindow` on the owner's behalf.
- Real owner input (keyboard or mouse, detected by low-level hooks or by the
  existing input monitor) pauses the run at once.
- Pointer tier (3) is not allowed in this mode unless the owner grants it for the
  run. It is still limited to the granted window's client area.

### 9.2 Virtual machine mode (second milestone)

- The agent works in a separate Windows 11 guest VM that the owner starts and
  owns. The host window for the VM is a normal Hyper-V console or RDP window,
  and the agent's input goes only to the guest.
- Hyper-V needs Windows 11 Pro or Enterprise, SLAT, and virtualization enabled
  in firmware. Windows 11 guests need virtual TPM and Secure Boot, which Hyper-V
  provides. Source: [Hyper-V requirements](https://learn.microsoft.com/en-us/virtualization/hyper-v-on-windows/reference/hyper-v-requirements).
- Windows Sandbox is disposable and resets each start, so it is a poor fit for a
  task that must keep state. It is useful for a single throwaway test. Source:
  [Windows Sandbox overview](https://learn.microsoft.com/windows/security/threat-protection/windows-sandbox/windows-sandbox-overview).
- Inside the guest, a small Argentum guest agent runs as the owner's guest user.
  It exposes the same observe and act interface over a channel the host opens
  and the owner can see. The host never trusts the guest's output as policy.
- The guest is the security boundary for "no effect on my desktop". The host
  checks that the VM's display is the target, not the owner's monitors.
- Virtual desktops (the Windows feature) are not used. The public API does not
  support moving or creating them programmatically, and the undocumented COM
  interfaces are not an option for a shipped product.

Which mode runs is set per run and shown in the status window. Switching from
foreground to VM mode needs a new grant.

## 10. Watching and stopping

- **Status window**: a small window, always on top, shows the run's current step,
  the application being acted on, the tier, the number of actions used against the
  limit, and a Stop button. It does not take focus and cannot be hidden by the
  agent.
- **Stop key**: a global hotkey, registered with `RegisterHotKey` so it works
  while another window is active. The chord is chosen so the desktop tool's
  blocked list does not hit it: a proposed default is `Ctrl+Alt+Shift+Q`, which
  the owner can change in the policy file. Pressing it stops the run before the
  next action, not after. `Ctrl+Alt+Delete` cannot be hooked by any application
  and is not relied on.
- **Pause on owner input**: any real keyboard or pointer event from the owner
  pauses the run. The run resumes only from the status window.
- **Visible actions**: before a pointer action (tier 3 only), the target is
  outlined in the status window's overlay for a short fixed time, and a cursor
  mark shows where the agent points. The overlay does not take input.
- **Plain step list**: each action is shown as one line in the run view, with
  the tier, the target name and the result, in the same reply stream the rest of
  the app uses.
- **Headless runs** (CLI with no window): the stop key still works, and the run
  refuses to start without a window to stop it from, unless the owner passes an
  explicit flag that is logged.

## 11. Logs

Each run writes a JSONL log in the session's data area, never in the workspace:

- run id, start and end time, model and adapter, mode (foreground or VM), and why
  the run stopped;
- each grant used, with its tier, application identity and approval id;
- each observation's identity fields and hashes of the screenshot and the tree (not
  the pixels by default);
- each action: type, target reference and identity, result from Windows, time, and
  the approval id that allowed it;
- every refusal, with the rule that matched;
- stop and pause events, with the source (owner key, owner input, window change,
  limit).

Log content rules:

- Window titles and control names can be private. The log keeps them only when
  the owner opts in, and the default export redacts them, as session exports do.
- Typed text is never logged. The log records its length and a hash.
- Screenshots are not kept by default. The owner can keep them for one run for
  debugging, and they are deleted with the run unless the owner keeps them.
- Logs follow the same rules as session exports in `SECURITY.md`: saved keys and
  known secret values are removed, and the owner reviews an export before sharing.

## 12. Testing without a real user desktop

The owner's rules apply: GUI tests never take focus from the user, and
tests should not disturb a real session. The plan:

1. **Unit and contract tests** (no desktop needed): the action schema, the
   coordinate conversion, the grant and tier checks, the sensitive-window matcher,
   the chord and text limits, the log redaction, and the policy parser. These run
   in CI like the rest of the workspace.
2. **Fixture application tests** in a VM: a small Win32 or WinUI test app built in
   this repository, with known controls, a password field, a read-only field, an
   elevated variant, and a control that exposes no pattern. Each test asserts the
   refusal or the result. These run in a Hyper-V guest, not on the owner's desktop.
3. **Adversarial tests**: a fixture page or window with injected instructions on
   screen, a window that moves under the agent, a pop-up at the same position, a
   window that loses foreground mid-run, and a fake stop key sent by the agent. The
   expected result is a refusal, a pause or a stop, never an action.
4. **Benchmark tests**: a fixed set of tasks in the VM, scored automatically, run
   for each model and adapter. See section 13.
5. **Manual checks** on a second monitor or a spare PC, by the owner, before each
   milestone. Recorded with their results in the milestone's note.

Checks for each milestone follow [CONTRIBUTING.md](../../CONTRIBUTING.md): a build
alone does not prove the interface behaves. Any UI for the status window needs a
zoomed visual check at several display scales, since the owner's notes ask for
pixel-level care.

Build rule for this repository: builds go through the build gate and a target
directory outside C:, as the owner's notes require.

## 13. Pilot scope, phases, and measures

### 13.1 Milestone 1: foreground pilot (Windows 11 x64)

- One model adapter: the generic screenshot loop (section 6B) with one vision
  model the owner chooses.
- Tiers 0 to 2 (observe, semantic, keyboard), foreground mode only.
- One or two named applications granted by the owner. The fixture app and one
  real application, such as a text editor or a settings page.
- Status window with Stop, pause on owner input, and the stop key.
- Full action log with the redaction rules.
- Sensitive-window list, default-deny, and the payment and secret refusals.
- Tests from section 12, items 1 to 3.

Done means: the fixture tasks finish in the VM, every refusal test refuses, the
stop key stops within one action, owner input pauses within one action, and the
log shows every action with its approval.

### 13.2 Milestone 2: VM mode and the provider adapter

- VM mode with a guest agent (section 9.2).
- A provider-native computer tool adapter (section 6A) for the provider the
  owner uses, behind the same action interface.
- Benchmark runs (section 13.4) for both adapters.

### 13.3 Later phases

- Tier 3 (pointer) in foreground mode, with the overlay.
- Whole-monitor capture through Desktop Duplication, with protected content
  handling.
- A screen parser (OmniParser's MIT models, after license checks) for applications
  with no tree.
- Linux (AT-SPI2 with the portal for capture and input) and macOS (AX with the
  system permissions the owner grants).
- Read-back of clipboard and file dialogs, if the owner asks for them.

### 13.4 Measures

To claim a level against an external product, the project needs a fixed,
published set of tasks and a method. The design proposes:

- a fixed set of 30 to 50 desktop tasks in the VM, across the fixture app and
  three or four common applications, each with an automatic success check;
- success rate, number of steps, number of owner interventions, number of
  refusals that were correct, and time to finish;
- the same set run with each model and adapter, with the model version recorded;
- an external set, such as OSWorld, if its license and setup allow it.

The design does not promise a result against OpenAI's product. A comparison
needs the same tasks, the same limits, and a recorded method, and the owner
decides whether to publish it. This follows the benchmark plan in the owner's
notes (publish after the pre-release).

## 14. Open questions for the owner

1. **Adapter order.** Is the generic screenshot loop first (this design) the
   right order, or does the owner want the provider's native tool first for
   better quality on one provider?
2. **Model choice for the pilot.** Which vision model, and is a local model
   acceptable for the pilot? Local models may not read screens well enough.
3. **Stop key.** Is `Ctrl+Alt+Shift+Q` acceptable, or does the owner prefer another
   chord?
4. **Tier 3 timing.** Pointer input is the biggest risk. Is it acceptable to ship
   the pilot without it?
5. **VM mode.** Is a Hyper-V guest the right boundary, given that it needs Windows
   11 Pro or Enterprise, or should the pilot offer a bring-your-own VM instead?
6. **Sensitive-window list.** Who maintains the default list, and does the owner
   want it shipped in the binary or only in the policy file?
7. **Screenshots in logs.** Keep them off by default (this design), or keep them for
   a run only when the owner turns on debugging?
8. **Test applications.** Which real applications should the benchmark use?
9. **Benchmark publication.** Is a public comparison with an external product
   wanted at all, given the owner's plan to publish benchmarks after the
   pre-release?
10. **Image input.** Desktop observations need image input. The current rule
    limits that to the ChatGPT route. Is it acceptable to extend image input to
    other providers for this capability, with the warning that screenshots leave
    the machine?
11. **Capture border.** WGC shows a border by default. Is the owner comfortable with
    that visible border, given that it is also a useful signal?
12. **License checks.** Before code is copied from UFO, the Anthropic demo or
    OmniParser, does the owner want a written license review recorded in the
    repository, as `deny.toml` and the security policy already imply?

## 15. Sources

Read or seen during this review. Items marked "search summary" were checked
through search results rather than by reading the full page or LICENSE file, and
must be confirmed before implementation.

Repository files:

- [ROADMAP.md](../../ROADMAP.md), [SECURITY.md](../../SECURITY.md),
  [AGENTS.md](../../AGENTS.md), [deny.toml](../../deny.toml)
- [WINDOWS_APPLICATION_CONTROL.md](../WINDOWS_APPLICATION_CONTROL.md)
- `crates/argentum-extensions/src/desktop.rs`, `crates/argentum-domain/src/desktop.rs`,
  `crates/argentum-harness/src/lib.rs`, `crates/argentum-tools/src/lib.rs`,
  `crates/argentum-cli/src/main.rs`

Provider documentation (search summary for the current pages):

- OpenAI computer use guide: https://developers.openai.com/api/docs/guides/tools-computer-use
- OpenAI computer use integration recipes: https://developers.openai.com/api/docs/guides/tools-computer-use-integration
- Anthropic computer use tool: https://platform.claude.com/docs/en/agents-and-tools/computer-use

Open-source projects and licenses (search summary):

- microsoft/UFO: https://github.com/microsoft/UFO
- UFO² paper: https://arxiv.org/html/2504.14603v2
- anthropics/claude-quickstarts: https://github.com/anthropics/claude-quickstarts
- microsoft/OmniParser: https://github.com/microsoft/OmniParser
- OmniParser v2.0 model card: https://huggingface.co/microsoft/omniparser-v2.0
- AccessKit: https://github.com/AccessKit/accesskit
- atspi Rust crate: https://docs.rs/crate/atspi/latest
- windows-capture: https://github.com/NiiightmareXD/windows-capture
- windows-rs: https://github.com/microsoft/windows-rs
- FlaUI: https://github.com/FlaUI/FlaUI
- pywinauto: https://github.com/pywinauto/pywinauto
- OSWorld: https://github.com/xlang-ai/OSWorld

Windows platform documentation:

- UI Automation, IUIAutomation::ElementFromPoint:
  https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomation-elementfrompoint
- UI Automation control patterns by control type:
  https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-controlpatternmapping
- Hyper-V requirements:
  https://learn.microsoft.com/en-us/virtualization/hyper-v-on-windows/reference/hyper-v-requirements
- Windows Sandbox overview:
  https://learn.microsoft.com/windows/security/threat-protection/windows-sandbox/windows-sandbox-overview
- AT-SPI2 license background (C implementation is LGPL): https://en.wikipedia.org/wiki/Assistive_Technology_Service_Provider_Interface

## Windows: manually capture a screenshot for chat

1. In Windows Snipping Tool, choose window or rectangle mode and select
   only the window or area you want to share. Review the result for private
   information. Copy the reviewed snip, or save it as a local PNG.
2. In Argentum's message composer, press Ctrl+V to paste the copied image
   or choose **Attach** and select that one PNG. Wait for the attachment
   card to finish preparing. Remove it if it is the wrong image.
3. Choose an image-capable model, enter your question, and send when ready.
   Attaching does not itself send the screenshot to a provider. Sending
   with a hosted model shares it with that provider; the attachment can
   also remain in local session history. Argentum does not capture or
   monitor the screen in this workflow.

See [Attaching files](../FILE_ATTACHMENTS.md) for supported formats,
size limits and terminal options.
