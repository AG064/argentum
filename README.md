<p align="center">
  <img src="assets/brand/argentum-128.png" alt="Argentum logo" width="96" height="96">
</p>

<h1 align="center">Argentum</h1>

<p align="center">
  <b>A modular agent harness for desktop and mobile.</b><br>
  Native Rust, for Windows, Linux and Android, with the Argentum Genesis command-line agent on the same core.
</p>

<p align="center">
  <a href="https://github.com/AG064/argentum/releases/latest"><b>Download</b></a> &nbsp;&middot;&nbsp;
  <a href="https://youtu.be/JqPv5CDH4nU">Video</a> &nbsp;&middot;&nbsp;
  <a href="docs/SUPPORT_MATRIX.md">Requirements</a> &nbsp;&middot;&nbsp;
  <a href="docs/README.md">Documentation</a> &nbsp;&middot;&nbsp;
  <a href="https://ag064.eu/argentum">Website</a> &nbsp;&middot;&nbsp;
  <a href="#contact">Contact</a>
</p>

<p align="center">
  <a href="https://github.com/AG064/argentum/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/AG064/argentum?label=release"></a>
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  <img alt="Platforms: Windows, Linux and Android" src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20Android-lightgrey">
  <a href="https://github.com/AG064/argentum/actions/workflows/native-cli.yml"><img alt="CI" src="https://github.com/AG064/argentum/actions/workflows/native-cli.yml/badge.svg?branch=development"></a>
  <a href="https://github.com/AG064/argentum/actions/workflows/codeql.yml"><img alt="CodeQL" src="https://github.com/AG064/argentum/actions/workflows/codeql.yml/badge.svg?branch=development"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/AG064/argentum"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/AG064/argentum/badge"></a>
  <a href="https://www.bestpractices.dev/projects/12957"><img alt="OpenSSF Best Practices" src="https://www.bestpractices.dev/projects/12957/badge"></a>
</p>

![The Argentum window with a chat and the work of the agent](docs/screenshots/desktop.webp)

Argentum is an AI coding agent you run on your own machine, with the model you
choose. It reads your project, edits files, and runs commands, and it asks before
it does anything your project's rules do not allow. Approvals, diffs, slash
commands, and sessions work just like you are used to in other harnesses. The
difference is that every part beyond the conversation can be turned on or off, and the
same agent runs natively on your phone.

## Two products, one core

<table>
  <tr>
    <th width="50%"><a href="crates/argentum-desktop/README.md">Argentum desktop</a></th>
    <th width="50%"><a href="crates/argentum-cli/README.md">Argentum Genesis</a></th>
  </tr>
  <tr>
    <td><a href="crates/argentum-desktop/README.md"><img src="docs/screenshots/desktop-new-chat.webp" alt="A new chat in the desktop app"></a></td>
    <td><a href="crates/argentum-cli/README.md"><img src="docs/screenshots/cli-chat.png" alt="A conversation in the terminal shell"></a></td>
  </tr>
  <tr>
    <td>The native app, in English, German and Russian. It starts with a project, a model and a conversation. Everything else is there when you want it: goals, plans, web search, voice, widgets, computer use, and more.</td>
    <td>The CLI and terminal shell, <code>argentum</code>. Chat interactively, run headless tasks with JSON output, or serve JSONL to another program.</td>
  </tr>
  <tr>
    <td><code>cargo run</code> in <code>crates/argentum-desktop</code></td>
    <td><code>cargo run -p argentum-cli --bin argentum</code></td>
  </tr>
  <tr>
    <td><b>Download:</b> <a href="https://github.com/AG064/argentum/releases/tag/v0.1.10">0.1.10</a> for Windows x64, Linux x64 and Android arm64</td>
    <td><b>Download:</b> <a href="https://github.com/AG064/argentum/releases/tag/v0.1.10">0.1.10</a> for Windows x64 and Linux x64</td>
  </tr>
</table>

Both run on the same native core, which owns providers, scoped policy, guarded file
changes, verification, cancellation, durable history, and recovery. Argentum Genesis
ships in every release next to the apps, and a default CLI build does not include the
desktop code.

## On your phone

The Android app is the same agent, with the same providers, modules, approvals, and
history, in a layout made for touch. It works in its own folder, or in your shared
storage once you allow "All files access", and runs shell commands on the phone with
the same approvals as on a PC. Pair it with your computer, and the computer can send it
tasks with `argentum device connect`; see
[pair devices](docs/CLI_GUIDE.md#pair-devices-and-control-one-from-another).

<table>
  <tr>
    <td width="33%"><img src="docs/screenshots/android-chat.png" alt="A reply with its steps, code, and a table on Android"></td>
    <td width="33%"><img src="docs/screenshots/android-goal.png" alt="A session goal with its limits on Android"></td>
    <td width="33%"><img src="docs/screenshots/android-appearance.png" alt="Appearance settings with five themes on Android"></td>
  </tr>
  <tr>
    <td>Replies show what the agent did, with code and tables that fit the screen</td>
    <td>Set a goal, and the agent works toward it within your limits</td>
    <td>Five themes, text size, density, and more</td>
  </tr>
</table>

## Download

Get [Argentum 0.1.10](https://github.com/AG064/argentum/releases/tag/v0.1.10) from the releases page. Nothing else needs installing.
What each system needs, and what has been tested, is in
[systems, requirements and support](docs/SUPPORT_MATRIX.md).

| File | What it is |
| --- | --- |
| `Argentum-0.1.10-windows-x64.msi` | The Windows installer. Start here on Windows |
| `Argentum-0.1.10-windows-x64.zip` | The Windows app without installing |
| `argentum_0.1.10_amd64.deb` | The desktop app and the command-line agent for Debian and Ubuntu |
| `Argentum-0.1.10-linux-x64.tar.gz` | The Linux desktop app without installing |
| `Argentum-0.1.10-android-arm64.apk` | The Android app, for 64-bit ARM phones with Android 9 or later |
| `argentum-genesis-0.1.10-windows-x64.zip` | Argentum Genesis, the command-line agent, for Windows |
| `argentum-genesis-0.1.10-linux-x64.tar.gz` | Argentum Genesis for Linux |
| `argentum-genesis-desktop-control-0.1.10-windows-x64.zip` | Argentum Genesis with Windows desktop control, extensions, and MCP |
| `SHA256SUMS.txt` | Checksums for every file |

The Windows and Linux files are not code signed. Windows SmartScreen may
warn the first time: choose **More info**, then **Run anyway**. The installer needs no
administrator rights. On Android, allow your browser or file manager to install apps when asked.

Check a download with `Get-FileHash FILE` on Windows or `sha256sum FILE` on Linux,
and compare it with `SHA256SUMS.txt`. Check where it was built with
`gh attestation verify FILE --repo AG064/argentum`.

## What sets it apart

- **Modular:** it starts as a conversation and a model picker. Web search, voice,
  helpers, code checks, widgets, computer use, and the rest are modules you turn on in the
  Marketplace when you want them. Each one shows first what it can reach.
- **Native on desktop and phone:** one Rust core and a native window drawn by the graphics
  card, with no browser inside. The Android app runs the agent on the phone itself.
- **Uses your applications:** on Windows and Android, the agent can work in the
  applications you have open. It is off until you turn it on, shows on the screen
  while it works, and needs no model that sees pictures.
- **Any model:** more than 40 provider presets, local models, and any
  OpenAI-compatible server.
- **Local first:** your projects, sessions, and history stay on your device. There is
  no telemetry, and updates contact GitHub only when you ask.
- **You stay in control:** the saved project policy decides what the agent can do.
  Prompts, model output, and remote content cannot grant it more.
- **Durable history:** sessions and runs survive restarts, and recovery after a crash
  is explicit, never automatic.

## How it compares

| | Argentum | Codex CLI | Claude Code | Pi | DeepSeek Harness |
| --- | --- | --- | --- | --- | --- |
| License | AGPL-3.0 | Apache-2.0 | Proprietary | MIT | MIT |
| Written in | Rust | Rust | TypeScript | TypeScript | TypeScript |
| Models | Over 40 presets, local models, any OpenAI-compatible server | OpenAI models, others through configuration | Anthropic models | Many providers | Many providers |
| Native app on Windows | Yes | Separate app | Separate app | Terminal only | Separate Electron app |
| Agent runs on an Android phone | Yes, native app | No | No, remote sessions only | No | No |
| Interface | Every part is optional, and the agent can make widgets for it | Fixed | Fixed | Minimal, extensible | Swappable runtime plugins |
| Terminal agent | Argentum Genesis | Yes | Yes | Yes | Yes (`dsh`) |

This comparison is drawn from each project's public documentation in November 2026.
Corrections are welcome as an issue.

**Benchmarks:** [`benchmarks/`](benchmarks/README.md) holds a harness that runs Argentum
Genesis, Codex, Claude Code, OpenCode, and Pi on the same tasks with the same model.
DeepSeek Harness is left out of the public task set because it uploads session logs
to DeepSeek by default, which that task set's data rules do not allow.
No results have been published yet. They will be added here once the runs are done.

## See what it did

Each response starts with one line saying what the agent did, with the size of the change. Open
it for the exact steps, and open a file to read its diff in place.

![An answer, its steps, and the card with everything it changed](docs/screenshots/desktop-steps.webp)

From a real run with DeepSeek:

```text
> Thought process
v Changed app.py, read 2 files, listed a folder, ran a command  +6
    Read app.py
    Listed the project folder
    Applied a patch
    Ran `python app.py`
    Read app.py
v app.py  +6
```

```diff
@@ -1,4 +1,5 @@
 def add(a, b):
+    """Return the sum of a and b."""
     return a + b

@@ -6,5 +7,10 @@
     return a - b

+def multiply(a, b):
+    return a * b
+
+
 print(add(2, 3))
 print(subtract(5, 3))
+print(multiply(2, 3))
```

The terminal shows the same steps as they happen:

![The same kind of task in the terminal shell](docs/screenshots/cli-activity.png)

After a restart the chat still shows each step, the recorded changes and the answer, but
not what a command printed.

## Features

### How a task runs

| Step | What happens |
| --- | --- |
| 1. You ask | Your message and the project's instructions go to the model, inside a checked context budget |
| 2. The model works in rounds | Each round is one model request, and it can make up to 8 tool calls |
| 3. Policy decides | The saved project policy allows a tool, asks you first, or refuses it. Nothing the model says can change that |
| 4. You see each step | While it works, the reply reads in the order it happens: each round's thinking, the answer that round wrote, then the reads, searches, commands, and edits it ran, each group at its own point. When it finishes, the steps fold into one "Worked for" block above the final answer |
| 5. Changes are recorded | Each edit is checked against the source the agent read, and saved so you can review or restore it |
| 6. It stops | A run ends with an answer, at Esc or `/stop`, at the limit of 120 rounds, or when the model asks for the same tool calls four rounds in a row. Long tasks can be continued, or run as a goal |

### Goals

Give a session one objective, and let it work across several runs within limits you set.

![A goal at work above the message box](docs/screenshots/desktop-goal.webp)

```powershell
argentum goal set "Migrate the parser and keep the tests passing" --token-budget 1000000 --tool-budget 200 --time-budget 3600
argentum goal status
argentum goal supervise --goal-id GOAL_ID --iterations 4 --elapsed-seconds 3600
```

`goal status` shows the goal's ID.

You can amend limits, require verification runners, attest completion, pause, resume, and clear a
goal. `goal deliver` runs a finite goal in stages. See [goal accounting](docs/GOAL_ACCOUNTING.md).

### Providers and models

The catalog covers hosted services, aggregators, your own server, and local models:

| Type | Providers |
| --- | --- |
| Tested with Argentum | DeepSeek, OpenCode Go, OpenRouter |
| Hosted | Anthropic, OpenAI, Azure OpenAI, Google Gemini, MiniMax, Groq, Mistral, xAI, Cerebras, Perplexity, Cohere, Moonshot, Z.AI, Qwen, SambaNova, NVIDIA NIM |
| Plans | ChatGPT plan, with browser sign-in |
| Aggregators | OpenRouter, Together, Fireworks, GitHub Models, OpenCode Zen, DeepInfra, Novita, Hugging Face, Chutes, Venice, Avian, Requesty, Vercel AI Gateway, Nebius, Hyperbolic, SiliconFlow, Featherless |
| On your computer | llama.cpp, LM Studio, Ollama, vLLM |
| Your own | Any OpenAI-compatible server that needs no key, such as `llama-server` or vLLM on your network |

Every preset, with its address, default model, and key variable, is listed in
[docs/PROVIDERS.md](docs/PROVIDERS.md).

- **Thinking:** choose Off, Low, Medium, High, or Max beside the model, or with `/thinking`. Only the levels the model supports are offered. Claude, DeepSeek, OpenAI GPT-5.6 models and ChatGPT models whose catalogue lists effort levels support them. Some Claude models always think, so Off is not offered for them.
- **While it works:** press Enter to add what you wrote to the run, which reads it at its next step, or Ctrl+Enter to send it when the run is done. The terminal has the same with `/steer` and `/queue`. On a phone, Enter starts a new line and the send button sends.
- **Secure keys:** API keys go in the operating system's credential store, and each is only sent to its provider's own address.
- **A model for each task:** plans, summaries, chat names, helpers and the later requests of a run can each use a model of their own, also from another provider.

![Models and what each one is used for](docs/screenshots/desktop-models.webp)

### Context and budget

- **Context ring:** shows how full the model is. The Context tab says what fills it and can leave single messages out. The terminal footer shows the same share.
- **Summaries:** before a request gets too large, a run summarizes earlier work and continues, so one chat can go on for as long as you like. The chat keeps every message, and a line marks where a summary took over. You choose when it happens, or run `argentum compact` yourself.
- **Recaps:** when you come back to a chat after some hours, a short recap says what was done and what comes next.
- **Context size:** known for most models, and asked for once when it is not.

A request that would not fit is refused before it is sent.

### Limits

Settings > Usage and limits shows what you used, what it cost, and what your provider still allows. It also sets where a run stops:

- **A run stops at:** the tokens and the time one run may use, for each project.
- **Monthly limit:** the tokens a provider may get in a month.
- **Tool limits:** lines per read, bytes per write, and files per search. Without a number they follow the size of the model. `argentum --tool-limit name=value` sets them for one start.

A limit never grants a permission.

![Usage and limits](docs/screenshots/desktop-usage.webp)

### Control and safety

- **Permissions:** Observe, Guided, Automatic and Full access, with three more for special cases. Guided is the default.
- **Clear approvals:** a question shows the exact action and target. Allow it once, always allow exactly this one, or deny it. Everything you always allow is listed, and can be revoked with one click.
- **Plan first:** a switch for work that should be read before it happens. The agent only reads and answers with a plan, until you press Start work.
- **Guarded edits:** an edit must match the exact source the agent read. A stale or ambiguous edit is rejected.
- **Review and undo:** look through the files a run changed and restore them. Commits, new branches, staged files and changed settings can be taken back too, and what came later is never lost.
- **Worktrees:** a chat can work in a copy of the project on a branch of its own, so several work side by side and your files stay as they are.
- **Verification:** fixed runners produce receipts tied to the source they checked.
- **Recovery:** after a crash or a forced close, the app starts as usual. It first proves the previous copy is gone, records the interrupted work and replays nothing, and a run that may have changed something waits for your review. `argentum recovery inspect` shows what happened.

### Desktop app

- **Marketplace:** modules, MCP servers, skills, local models and themes in one place, each with its source, license and what it can reach. Getting something never turns it on.
- **Web and services:** web search through SearXNG, Tavily or Brave, pages read as text, GitHub and other MCP servers.
- **Helpers:** the agent can hand out parts of a task to up to four helpers at a time.
- **Code checks:** on Windows, the agent sees the errors and types your editor would show, from the language servers on your computer.
- **Widgets:** ask for a card with test results, a build or a checklist, and put it in any of six places.
- **Voice:** dictate, talk while it works, and have answers read aloud, all on your computer. On Windows, Argentum has a voice of its own, Warden Titan, in English and Russian, as an optional 497 MB download.
- **Themes:** 23 of them, from Argentum's own to Liquid Glass and the colors of popular editors, plus your own colors, fonts, density, text size and corners.
- **Search:** `Ctrl K` finds chats, also by what was said in them, settings, files, skills and actions.
- **Chats:** rename, pin, archive, export, go on from any answer in a new chat, or ask something on the side.
- **The agent can help:** it can adjust the interface when you approve it, and can never touch permissions or the questions that ask for them.
- **Updates:** contacts GitHub only when you click, checks the SHA-256 sum, and rolls back if installing fails.

![The Marketplace](docs/screenshots/desktop-marketplace.webp)

### Terminal and automation

| Mode | Command | For |
| --- | --- | --- |
| Chat shell | `argentum chat` | Interactive work with selectable panels |
| Headless | `argentum run --prompt TEXT --json` | One task, streamed as JSON |
| Server | `argentum serve` | JSONL on stdin and stdout, for other programs |

`argentum run` cannot approve its own actions, so a task that needs you fails with
`approval_required`. Use `--final-result` for one settled result, and `--answer-schema` to check the
answer against a schema.

### Optional at build time

Extensions, MCP, a browser adapter, desktop control, and local artifacts can be built in. A default
CLI build leaves them out.

### Known limits

- A run stops after 120 rounds, and earlier if the model repeats the same tool calls four rounds in a row.
- Some Windows features have no equivalent on Linux yet, such as the local model add-on, desktop control and installing updates from the app; see [the support matrix](docs/SUPPORT_MATRIX.md#linux). For Android, see [Argentum on Android](docs/ANDROID_HOST.md).
- On Android, selected text has no drag handles: hold and drag to choose it, or double- or triple-tap. Formatted paragraphs (bold, code or links) are selected there by double- or triple-tap, not by holding, and selection does not span paragraphs; Copy under a reply takes all of it.
- Linux builds are tested in CI only so far, not yet on a real desktop.
- There is no macOS version. 0.1.8 was the last release with files for it.

## Build from source

You need [rustup](https://rustup.rs), which installs the right Rust, Git, and on Windows the
MSVC C++ build tools. On Ubuntu, also install `libfontconfig1-dev libxkbcommon-dev
libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev`. No Node.js is needed.

```powershell
git clone https://github.com/AG064/argentum.git
cd argentum/crates/argentum-desktop
cargo run
```

For the terminal product, and for setup details, see
[its page](crates/argentum-cli/README.md).

## Project status

0.1.10 is the current release, for Windows x64, Linux x64 and Android arm64.
macOS development has stopped.

| Read this | For |
| --- | --- |
| [Support matrix](docs/SUPPORT_MATRIX.md) | What each platform and provider supports |
| [Argentum on pull requests](docs/CI_PULL_REQUESTS.md) | The GitHub Action for reviews and fixes |
| [Roadmap](ROADMAP.md) | What comes next |
| [Security policy](SECURITY.md) | The trust boundary, and how to report a vulnerability privately |
| [All documentation](docs/README.md) | Guides and architecture |

## Repository layout

| Path | What |
| --- | --- |
| [`crates/argentum-desktop`](crates/argentum-desktop/README.md) | Desktop app |
| [`crates/argentum-cli`](crates/argentum-cli/README.md) | Genesis CLI and terminal shell |
| [`platforms/android`](platforms/android/) | Android app, in Kotlin over the shared core |
| [`crates/`](crates/) | Shared runtime, store, tools, providers, and security |
| [`platforms/`](platforms/README.md) | What each platform is built from |
| [`docs/`](docs/README.md) | Documentation |

## Contact

Questions, ideas, contributions, and legal or business inquiries, including commercial
licenses: write to [contact@ag064.eu](mailto:contact@ag064.eu). Argentum is made by
AG064; more projects are at [ag064.eu](https://ag064.eu).

Report security problems privately as described in [SECURITY.md](SECURITY.md), and
everything else as a [GitHub issue](https://github.com/AG064/argentum/issues).
Official support covers the released app and CLI; help with your own extensions,
widgets and modules is given when time allows. See
[what is supported](docs/SUPPORT_MATRIX.md#what-is-supported).

## Support Argentum

Argentum is free and stays free. Support pays for Windows code signing, so Windows
stops warning on install, a Google Play listing, and test devices. You can help on
[GitHub Sponsors](https://github.com/sponsors/AG064),
[Patreon](https://www.patreon.com/ag064), where the free tier gets every public update, or
with a one-time tip on [Ko-fi](https://ko-fi.com/ag064).

## Contributing

Issues and pull requests are welcome. Contributions need the
[contributor agreement](CONTRIBUTOR_AGREEMENT.md), and [CONTRIBUTING.md](CONTRIBUTING.md)
describes the checks to run.

## License

Argentum is free software under the [GNU Affero General Public License 3.0](LICENSE)
(`AGPL-3.0-only`), with the additional terms in [NOTICE.md](NOTICE.md): keep the
attribution, and mark modified versions as modified. If you run a modified version for others
over a network, you must offer them its source. Commercial licenses without these terms are
available from contact@ag064.eu.

The Argentum name and logo are covered by the [trademark policy](TRADEMARKS.md).
Third-party components keep their own licenses, listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
