# Security policy

## Supported versions

| Version | Security fixes |
| --- | --- |
| 0.1.x | Yes, in the latest 0.1 release |
| Older builds | No |

Fixes land on the `development` branch first and ship in the next release.

## Reporting a vulnerability

Report it privately, in one of two ways:

- GitHub: open the repository's **Security** tab and choose **Report a vulnerability**.
- Email: contact@ag064.eu

Include the Argentum version, your platform, the steps to reproduce, and what an attacker could do. Do not include real API keys or private data. Please do not open a public issue or pull request about it until the report has been assessed. The maintainer aims to reply within seven days.

## Scope

In scope:

- the Windows desktop app and installer
- the Linux builds of the desktop app and the CLI
- the Android app
- the Argentum Genesis command-line agent (`argentum`)
- the release files and the in-app update flow

Out of scope:

- the model providers you connect, and what they do with what you send them
- extensions and programs you install and approve yourself
- actions you approve, including anything done in Full Access
- a compromised operating system, administrator account, or device

## What Argentum protects against

Argentum is a single-user app. It limits what the agent can do on your behalf and treats everything that comes from a model or a tool as untrusted.

- **The saved policy decides.** The project's saved policy and permission profile decide what the agent may do. Prompts, model output, tool arguments, provider metadata, and web content cannot grant more.
- **Files stay in the project.** File tools resolve paths inside the project folder. Paths that go up a level, leave the folder, or pass through a symbolic link are refused.
- **Changes need approval.** Writing files, running shell commands, network access, and starting other programs ask first, unless your profile allows them. An approval covers the exact action it was given for. A changed command, argument, or path needs a new one. For a change to a file, the question shows the lines that would be added and removed, and says so where it shows only the start of a long one.
- **Edits are checked.** An edit must match the file the agent read. If the file changed in the meantime, the edit is refused. Every change is recorded and can be restored.
- **Child processes are contained.** Commands run with a cleared environment and limited output. On Windows they run in a job object with CPU and memory caps, and they are stopped when Argentum exits. On Linux and Android they run in their own process group, which is stopped as a whole, with no CPU, memory or process-count caps; a program that deliberately leaves its group can outlive the command.
- **Git is limited.** The agent can read status, diffs, logs, and branches, and with approval can add, commit, restore, and create branches and worktrees. It has no push, merge, rebase, reset, tag, or remote commands.
- **A chat in a worktree stays there.** You can let a chat work in a Git worktree beside the project. Its file tools and commands then use that folder instead of the project's, with the same policy and the same questions. MCP servers, skills and widgets still use the project folder. Only you can make a chat work there, bring its changes into the project, take them back, or remove the folder. Bringing never overwrites a change of yours: where both changed the same lines, nothing is written.
- **Language servers are programs.** The Code checks module lets the agent ask a language server that is already on your computer for errors, types and uses. Such a server works with your account's access, can use the network, for example to load packages, and can start other programs: rust-analyzer builds the project and runs its build scripts. So the module is off by default, each server asks before it starts, and "Always allow" covers that one server in that project. Argentum never looks for one inside the project, opens nothing a server names, and refuses the changes it asks for. A server ends when you turn the module off or take the approval back. Windows only.
- **The agent reaches the network only through modules you turn on.** Without them it reaches only the model provider you chose. The Web fetch, Web search and Web request modules are off by default. When on, every request needs your approval for its host (and, for web requests, its method), and an approval for a run, session or workspace does not count. Full Access, Developer and a Custom set you made do not ask. Local and private network addresses are refused unless you allow them in the module's settings. Web requests add no credentials of their own and refuse headers that carry them.
- **Three choices do not ask.** Full Access, Developer, and the Custom set you get by turning a tool on yourself run every enabled tool without a question: commands, the network and your applications included. In Developer and Custom, file tools stay in the project folder, but a program or an application works with your account's access. Modules stay off until you turn them on, and turning one on keeps the questions of your mode. When the agent asks to turn on a tool and you approve it, that does not end the other questions.
- **Those choices are local only.** Only you can make them, in the app or at the local command line. Remote clients, paired devices, and scripted clients cannot. Operating-system permissions still apply in Full Access.
- **Keys are stored by the system.** Provider keys are kept in Windows Credential Manager, the Linux kernel key store (in memory, cleared at restart) or the Android Keystore, and each key is only sent to the address of its own provider.
- **Command output is not saved for the model.** Later turns see only that a command ran and how it ended. While Argentum stays open, the agent can read the output of a recent command again in the same session with `read_output`, as long as the tool that ran it is still allowed. That copy is in memory only: it is never written to disk or put in a summary, it is gone when Argentum closes, and output that looks like a credential is left out. The exception is a command that failed or timed out: up to 4 KiB of its output is kept with the session, so the agent can tell why. Searches keep up to 40 matching lines. Output and lines that look like they hold a key or password are not kept. This check works by pattern and can miss one.
- **Exports are redacted.** Session exports remove saved keys and known secret values. Review an export before you share it.

## What Argentum does not protect against

- Argentum is not an operating-system sandbox. A program you approve runs with your account's access.
- Anything you send to a model provider is handled under that provider's terms.
- Conversation history is stored in a local SQLite database protected by your account's file permissions. It is not encrypted by Argentum.
- A hostile user or malware on the same account can read Argentum's data.

## Optional features and their defaults

| Feature | Default |
| --- | --- |
| Page reader module | Off. When on, a page loads as plain text when you enter its address or click a link. It runs no scripts, loads no pictures and keeps no cookies. No part of a page reaches a model unless you select it and put it into a message. The agent cannot use it. |
| Local model add-on (Windows) | Not installed. Downloads llama.cpp and a model only when you ask, from pinned addresses, and checks their SHA-256. It runs as a separate process on 127.0.0.1. |
| Interface changes by the agent | Each change asks first, except under Full Access, Developer and a Custom set you made, and can be undone. The agent cannot change permissions or the approval prompt. |
| Undoing what the agent did | Only you, at the computer Argentum runs on. The agent has no tool for it and a paired phone cannot ask for it. What takes an action back is recorded by Argentum from what it saw in Git before and after, never from what a model says. It runs fixed Git commands without hooks, never talks to a server, and never gives the agent more than it has: turning a capability on again is done in the settings. |
| Changes to Argentum by the agent | The agent can ask to turn capabilities on or off, switch the provider or model, and rename, pin or archive sessions. A change to capabilities, the provider or a model asks in every permission profile, and only you can approve it on the device Argentum runs on. The rest does not ask under Full Access, Developer and a Custom set you made. The approval says what a capability gives access to. The change takes effect after the turn, so a turn never gets more permissions while it runs. The agent cannot reach keys, permission profiles, approvals, module settings, hooks or external extensions. |
| Device pairing | Off until you pair a device. A paired device cannot choose Full Access, and the device doing the work keeps its own approvals. |
| Android "All files access" | Off. When you turn it on, the app can reach shared storage, and file tools still stay inside the folder you chose. |
| Android notifications and work in the background | While the agent works, a notification says so and keeps the app alive. It names the chat and says that it works, needs an answer, is done or failed, never what was written or run. An approval is answered in the app only, never from a notification. |
| MCP servers and skills | The default download contains the MCP client and portable skills, off by default. Nothing starts and nothing is contacted until you turn a server on yourself; that pins a local program by its SHA-256 or a remote server by its exact HTTPS origin, and asks the server once for its tools. While it is on, the agent sees its name, its tools and what they say about themselves, as untrusted text, and can read their definitions without a question. Each use of a tool follows your access mode, and the question names the server and the tool and shows the input, with hidden characters written out. "Always allow" covers that one tool with any input in this project, and ends when the server or the definition of the tool changes. Tools you leave out are neither shown nor accepted. A key goes only to its own server: to the address it was entered for, or to the program in the variable you named. Skills are text the agent reads; one whose files changed is not used until you turn it on again. Local MCP programs run with your account's access and only on Windows. On Android, MCP servers are reached over HTTPS only. |
| Windows computer use | Off. When on, the agent can read the text of your open windows, which goes to the model provider you chose, and press controls, click and type in your applications with your account's rights. For an application that draws its text itself, Argentum takes a picture of that window and reads the text on your computer; the picture is not saved or sent. Text in it that the application does not mark as a password can be read. The first use in a workspace asks and says this. After that, it looks at windows without asking, and pressing, clicking or typing asks as a command does. Full Access, Developer and a Custom set you made do not ask at all. Argentum's own windows, terminals, password managers, Windows settings and administrator windows are refused, and password fields are never read. An outline, a label and a cursor of its own that says each step mark the window while it is in use. They have the accent color of the theme, with a rim where that color would be hard to see. The question for permission beside a window keeps its own fixed colors. An application it uses can start programs or reach the network. The separate `argentum-genesis-desktop-control` download adds the Playwright browser adapter, which runs as a local program with your account's access only after you review and activate it. Node.js and the browser are installed separately. |
| Android phone use | Off twice: the owner turns on the accessibility service in Android settings, and Phone use in the Marketplace of Argentum. When both are on, the agent can open your applications, read the text they show, which goes to the model provider you chose, and press controls and type in them. No picture of the screen is taken. Text that an application does not mark as a password can be read. The first use in a workspace asks and says this. After that, it opens and reads applications without asking, and pressing or typing asks as a command does. Full Access, Developer and a Custom set you made do not ask at all. A run stays in one application. Argentum itself, Android settings, permission questions, known application stores and installers, the status bar, terminals and known password managers are refused, and password fields are never read. A frame, a cursor and a Stop button in the accent color of the theme show while a run uses the phone, and nothing works while the phone is locked. The service accepts requests only from inside the Argentum app and asks Android for events only during a run. |
| Local PDF artifacts | Not in any release file. Optional at build time. |
| Voice input and Read replies aloud (Windows and Android) | Off. The microphone is open only after you press Dictate, for two minutes at most, or Talk, until you press it again or say nothing for five minutes. The button says so for that whole time. On Android it also closes when you leave the app. Windows recognizes the words on this computer. On Android, only a recognizer and voices that work on the phone itself are used, and Android asks for the microphone the first time. Audio is not saved, logged or sent. Argentum's own voice (Windows) is a separate download that the owner starts; its files are pinned by size and SHA-256, are data and never run, and the text it reads stays on this computer. Dictate only adds words to the message box. Talk sends each phrase as your own message or note, with the same limits and approvals as typed text, and saying "stop" ends the run. No spoken word can approve anything or change a setting. The agent, a script and a paired device cannot open the microphone. |
| Learn from corrections | Off. Your corrections and copies of a project's CI, build and readme files are kept in the local database. They go to the selected model provider only when you compare versions or ask for a proposal, and no tool runs then. Only the owner at this computer can put new instructions into use, after a comparison. They are added to the prompt and change no tool, permission or approval. |
| Project memory | Notes are stored in the local database with the project, never in the repository unless you export them. The agent can only add notes, each one paragraph of at most 500 characters, and you can delete any. A note that looks like it holds a key or password is refused. Notes reach the model as data and cannot change permissions or approve anything. |
| Import from other agents | Reads Claude Code, Codex and OpenCode settings only when you open the import list. Imports only what you tick: MCP servers as drafts that are off, without environment or header values; skills and commands as new files in `.agents/skills`, without `allowed-tools`, never replacing a file. It grants no permission and cannot be started by the agent, over JSONL or from a paired device. |
| Images in messages module | Off. When on, pictures you attach go to the model provider you chose, with that message only. They are refused for a model that is known not to read images, and the message box says so when that is not known. They are not saved in the session or its export. |
| Widgets module | Off. When on, the agent can describe small cards that Argentum draws in the window. They hold no code and no permission. A command or a page that one reads waits for your yes to exactly that command or host, except under Full Access, Developer and a Custom set you made, and asks again when it changes. It is read again only while the widget is on the screen. Buttons fill the message box or open a file or an address, and never send or run anything. Only you, at the computer Argentum runs on, can give the yes. |
| Owner hooks | Off. Commands you write run before or after a tool and at run start and stop. Adding one is your yes to exactly that program and its arguments, so it does not ask again when it runs. Only local owner authority can add or remove one. Nothing from a model, a repository file, a remote client or a paired device can add one. A hook runs with your account's access, like any command you approve, and a script in the project that it starts runs as it is at that time. In a permission mode without commands no hook runs, and one that cannot run counts as failed. Hook output reaches the model as untrusted data. |
| Web fetch, Web search and Web request modules | Off. When on, each host asks first and redirects to another host ask again, except under Full Access, Developer and a Custom set you made; no cookies are kept and no script runs. Page text, search results and response bodies reach the model as untrusted data and cannot change permissions. Web search sends your query to the search address you set. Web request can send data (POST, PUT, PATCH, DELETE) to a host you approve or, under those three, to any public host, adds no credentials, and does not follow a redirected write. |

## Network use

Argentum contacts:

- the model provider you set up, at the address in its settings
- GitHub, only when you check for updates
- the download addresses of the local model add-on, only when you install it
- huggingface.co, only when you search, open or download in the model marketplace
- GitHub, when you press "Refresh speeds" in the model marketplace, for the community speed table
- a web page, only when you open it in the page reader
- a web page or your search address, only when the Web fetch or Web search module is on and you approve its host or chose not to be asked
- a web page that a widget shows, again at the interval you saw when you allowed it, only while the Widgets and Web fetch modules are on and the widget is on the screen
- an http or https address the agent asks for with the Web request module, only when that module is on and you approve its method and host
- an MCP server, only after you turn on the MCP servers and skills module and that server. A server that runs with Node.js gets its package from registry.npmjs.org when it starts for the first time
- raw.githubusercontent.com, only when you add a skill that others publish from the Marketplace, for its files, each compared with a SHA-256 in Argentum. Argentum's own skills come with the program
- the search service you chose for the Web search module, with the key you entered for it
- the address of a custom usage source, only after you add it in Settings or with `argentum usage source add`. Argentum sends it a GET request to read limits or a balance, with its key if you gave one, to that exact host only. It uses HTTPS (plain http only for localhost), never follows redirects, and reads at most 1 MiB. Only you can add one: the agent, a model, and remote clients cannot
- the official host of the provider you selected, to read its account balance or plan limits with the same key you set up for chat (see `docs/PROVIDERS.md`)

There is no telemetry.

### No telemetry rule

Argentum never sends usage data, analytics, crash reports, hardware details or
any other information about you or your machine on its own. This is a project
rule, not a setting:

- No analytics, telemetry or crash-reporting library is added, in Rust, npm or
  Gradle, and no code contacts an analytics or crash-reporting service.
- Information you choose to share, such as a measured model speed, is shown to
  you in full first and is sent only by you, from your browser, after you
  review it. Argentum does not send it.
- `scripts/check-no-telemetry.py` runs on every push and pull request (the
  "No telemetry" workflow) and fails if such a dependency or a known analytics
  host appears in the tracked files. A pull request that weakens this rule or
  the check is not accepted.

## Release integrity

- Every release has a `SHA256SUMS.txt` list, a GitHub build provenance attestation, and an SBOM.
- Check a file with `Get-FileHash FILE` on Windows or `sha256sum -c SHA256SUMS.txt` elsewhere, and check where it was built with `gh attestation verify FILE --repo AG064/argentum`.
- The Windows files are not code signed yet, so Windows SmartScreen may warn the first time.
- The Android APK is signed with the project's key in the release workflow. You can view the signer with `apksigner verify --print-certs FILE`.
- The in-app updater checks only when you ask. It verifies the download against `SHA256SUMS.txt` from the same release and rolls back if the install fails. That proves the file matches the release, not who published it.

## Dependencies and scanning

- **Choosing and tracking dependencies.** Rust dependencies come from crates.io
  through Cargo and Android dependencies from Maven Central through Gradle. Each is
  declared in the workspace manifests and locked in `Cargo.lock`. A new dependency
  must be maintained, permissively or AGPL-compatibly licensed (the allowed list is
  in `deny.toml`), and come from a known registry. Dependabot proposes updates.
  There is one exception, approved by the owner on 2026-12-23: `pokka-core`, the
  speech engine behind Argentum's own voice, is not in a registry. A reviewed and
  reduced copy of release 1.0.5 is kept in `third-party/pokka-core`, with its source,
  checksum and changes in `third-party/README.md`. It never updates by itself, and
  neither Dependabot nor the advisory database covers it, so a new version needs the
  same review by hand.
- **Known vulnerabilities and licenses (SCA).** `cargo deny` checks every push and
  pull request against the RustSec advisory database, the license allow-list and
  the allowed sources, and fails on a violation. An advisory that affects shipped
  code is fixed before the next release, and at the latest within 60 days of
  publication. An advisory that does not affect Argentum may only be ignored with a
  written reason and a review date, in `deny.toml` or `osv-scanner.toml`. These
  decisions are published as an OpenVEX document in `vex/argentum.openvex.json`,
  which `scripts/vex.py` builds and CI checks against those files. No release
  is made while `cargo deny` fails.
- **Code scanning (SAST).** CodeQL and Clippy run on every push and pull request.
  A CodeQL security finding of high or critical severity is fixed before the next
  release; the branch ruleset blocks merging a pull request that introduces one.
  Lower findings are fixed or dismissed with a written reason.
- **Fixed vulnerabilities are published** in the release notes with their CVE, GHSA
  or RustSec ID, and in GitHub security advisories for Argentum's own code.

## Secrets used by the project

- Never commit API keys, tokens, signing keys, keystores, or private data. GitHub
  secret scanning with push protection is on.
- Release signing keys and CI credentials live only in GitHub Actions secrets and
  in an offline backup. Only the maintainer, and the successor named in
  [GOVERNANCE.md](GOVERNANCE.md), can reach them.
- Workflows get read-only tokens by default, and each job asks only for the
  permissions it needs. Pull requests from forks get no secrets.
- A secret is rotated when someone with access leaves, or when it may have been
  exposed.

## For contributors

- Pull requests run formatting, Clippy, tests, and `cargo deny` against `deny.toml` in CI.
