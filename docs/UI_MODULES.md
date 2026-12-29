# Interface modules

## Shape of the interface

The chat, the message box with its model and mode, and the approval prompt are always
there and have no switch.

**While a run works,** a message you send joins it at its next step. `Ctrl Enter` sends it
after the run instead. Up to 16 messages can wait. A run that failed or was stopped keeps
them waiting until you send or remove them. A message that no run took goes to your drafts.

**The steps** show where they happened, in order: what the model thought, what it wrote, and
what it did. When the run is done, everything before the answer folds into one line, "Worked
for 2m 5s". Open it to see the same steps with their times, and open a step to see the
command or the change. A command that waits for your approval is shown in full, with control
characters and direction overrides written out.

**Everything else is optional.** Settings > Appearance > What is shown has a switch for each
part. A new project shows all of them but the status bar. The side panel stays closed until
you open it, and its tabs appear only when there is something in them.

| Part | Its ID | What it adds |
| --- | --- | --- |
| Chat list | `sessions` | Your chats in the sidebar, under the folder each one works in or by day (`chat_list`) |
| Search and commands | `command-palette` | `Ctrl K` finds chats, settings, actions and what was said |
| Thinking and steps | `reasoning` | The line above each answer, with the steps inside |
| Context ring | `context-meter` | How full the context is. Click it for the details |
| Goal | `goal` | The goal above the message box, with its progress and limits |
| Plan | `plan` | The agent's plan, in the Work tab |
| Work | `activity` | How long each step of a run took |
| Changed files | `changes` | What the agent changed in this chat, with Restore |
| Git changes | `git` | What differs from the last commit |
| Files | `files` | The files of the project |
| Usage | `usage` | What fills the context, and what the chat cost |
| Model requests | `requests` | Each request: its size, its time, and what came from the cache |
| Session record | `trajectory` | The saved record of a chat |
| Status bar | `status-bar` | Context left, cost, provider limits and cache hits, as you choose |

The command line and the agent use the IDs. `argentum harness profile` switches several at
once: `focused`, `standard`, `review`, `trace` and `full`.

Work, Session record and Changed files come from services with the same names. Showing a
part starts its service. They only read the records of the chat.

Modules that add tools for the agent, such as Web pages, are in the Marketplace and in
[`AGENT_MODULES.md`](AGENT_MODULES.md). Getting one never turns it on, and its page shows
what it can reach before you do.

### Choose defaults for what the agent can do

Settings > Permissions has four modes: Observe, Guided, Automatic and Full access. **More
modes** has Conversation, in which the agent has no tools, and the others. A mode says what
runs, what asks and what is off. It does not change providers or clear messages, and an
existing project keeps its mode. A mode that allows more asks you to confirm it.

Turning a tool on yourself makes a Custom set, which runs what is on without asking. Turning
one off never takes a question away. Turning a module on keeps the mode and its questions.
Full access and Developer keep their name when you change a tool. They have every tool of
Argentum and of the modules that are on. Choosing a mode leaves the modules as they are,
except Observe and Conversation, which turn them off. A module that is off is not in the
list of tools.

## A module never grants authority

Turning a module on changes what is shown. The capability behind it is decided
separately, by the persisted project policy.

- Git changes runs `git` only when the `git.read` capability allows it. Diff requests
  accept only paths from the last status.
- The Page reader fetches only after a click, and only when the `browser.reader`
  capability allows it. It is off by default.

### What the Page reader is

It is a reader, not a web engine. It fetches a page once over http or
https, keeps no cookies, runs no script, and reduces the page to text blocks.
Argentum has no JavaScript runtime and no path that runs web content
(see `SECURITY.md`). Sites that need JavaScript will not work in it. Page content
is never stored, and no part of it reaches a model unless the owner selects it
and puts it into a message. Links in chat open here on a direct click while the
module is on. `argentum page ADDRESS` prints the same text in a terminal.

### What Git cannot fully prevent

Git commands run with fsmonitor, external diff, and textconv turned off. Filter
drivers defined in a repository's own config can still run during `git diff`, as
they would from a terminal. This is why the module stays behind the
external-process key.

## Customization

Appearance is a validated document, `UiPreferences`, stored once per installation
so it follows the user between workspaces. It holds the theme preset, color token
overrides, text size, corner roundness, density, fonts, column widths, panel side,
message bubbles, the material of panels and what is behind them, and reduced motion.

Every change is a `UiPatch`. The settings page, the JSONL protocol, and the agent
all send the same type down the same path, and a patch that fails validation
changes nothing. Validation enforces value ranges, known tokens only, and contrast:
primary and secondary text need 4.5:1 on their backgrounds, quiet text and the
accent 3:1. Translucent colors are composited first, so alpha cannot slip through.

## How the agent sees and changes the interface

The model gets two tools.

| Tool | Approval | Purpose |
| --- | --- | --- |
| `ui_inspect` | None | Every module and its state, the layout, every token with its role and value, presets, and the rules |
| `ui_update` | One per change | Apply a `UiPatch`, including modules |

Rules the agent cannot get around:

- `ui_update` shows a plain summary in the approval prompt, built from validated
  fields and never from free model text. Afterwards the app offers Undo.
- A bad patch is refused before any prompt, and the reason goes back to the model.
- The approval prompt uses fixed colors (`TrustTheme`), cannot be hidden, and paints
  above everything else. The conversation cannot be hidden either.
- There is no field for permissions, and none for interface text: the language is a
  choice between the files that come with the app. The agent cannot mark the first start
  as done, and it cannot reach updates.
- `ui_inspect` returns presentation facts only: no conversation text, paths,
  endpoints, or credentials.

## How the agent operates Argentum

Two more tools let the agent do what you would do in Settings, in the app and in the
CLI. You can ask it to "turn on web search" or "use the smaller model in this
session".

| Tool | Approval | Purpose |
| --- | --- | --- |
| `argentum_inspect` | None. Listing sessions asks, because their titles go to the model, unless you chose not to be asked | Capabilities and modules with their state, providers and models, token use, and what only you can do |
| `argentum_update` | One per request. A change to capabilities, the provider or a model asks in every permission profile | Turn capabilities on or off, switch the provider or model, set the model of this session, and rename, pin or archive sessions |

- The approval lists every change, what a capability gives access to, and any side
  effect. Where you chose not to be asked, it says that what you turn on works without asking.
- A longer approval does not cover a later request. Only you, at the computer or phone
  Argentum runs on, can approve.
- The permissions of a turn never change while it runs. Changes to capabilities, the
  provider and the model take effect when the turn ends. They are dropped when you
  stop the turn, close Argentum before it ends, or change the permissions yourself
  in between.
- The agent cannot add providers or keys, choose a permission profile, answer
  approvals, change module settings or hooks, allow external extensions, or change the
  workspace folder. It can tell you where to do that.
- `argentum_inspect` returns no keys, addresses, paths or conversation text.
- Both are capabilities you can turn off: **Argentum awareness** and **Argentum
  changes**. Changes are off in Read Only.

## Widgets

A widget is a small card that the agent makes for you, such as test results, a build,
open issues, or a checklist for a release. Ask for one in a chat: "Show the failing
tests in the sidebar". The module is off at first. Turn it on in the Marketplace, or
with `argentum harness capability module.widgets enable`.

The agent does not write code for the window. It describes the widget, and Argentum
draws it in your theme.

| Part | What it shows |
| --- | --- |
| `text`, `value`, `progress` | Words, one figure, or a share of a whole |
| `list`, `checklist`, `table` | Rows |
| `chart` | Bars or a line, with one series |
| `button` | Puts text into the message box, or opens a file of the project or an address |

A button never sends a message, runs a command or changes a setting.

### Where a widget stands

In the sidebar, above the message box, in the side panel, in the status bar, on the new
chat page, or over the window. The agent proposes a place and you decide: carry a widget
by its title, or open its menu and choose **Move to**. The menu also refreshes it, shows
it in every project, removes it, and opens the chat it was made in. A change by the
agent is shown as a notice with **Undo**. Settings > Appearance > Widgets lists all of
them.

A row above the message box starts with the icon for widgets, then the title and the
first figure. A label with a small first letter is read after its number, as in
"2 waiting for review".

A project shows up to 24 widgets.

### Where its values come from

| Source | Least time between readings | What it needs |
| --- | --- | --- |
| A file of the project | 2 seconds | The same permission as reading that file |
| A command | 10 seconds | Your yes to exactly that command |
| A web page | 60 seconds | The Web fetch module, and your yes to its host |
| Argentum: chats, tokens per day, changed files, goal | 2 seconds | Nothing. The values stay on this computer |

- A widget has no permissions of its own. A command or a page waits in the widget with
  the exact command or address and how often it is read, until you press **Always
  allow**. That yes is listed under Settings > Permissions > Always allowed, where you
  can take it back. In a mode that never asks, it runs without a question.
- A yes covers what was shown. When the agent changes the command, the widget asks again.
- A command may take 30 seconds, and a source may give 256 KB. Two commands or pages are
  read at a time.
- Only widgets on the screen are read.
- JSON is read as it is, and `{{tests.passed}}` in a text is replaced by that value.
  Other output is `{{text}}` and `{{lines}}`, and a command also has `{{exit}}`.

### In the command line

`argentum widgets` lists, prints, moves and removes them, and `argentum widgets set FILE`
keeps one that you wrote:

```json
{
  "id": "tests",
  "title": "Tests",
  "place": "sidebar",
  "source": { "file": "target/tests.json" },
  "every": 5,
  "parts": [
    { "kind": "progress", "label": "Passed", "value": "{{passed}}", "of": "{{all}}" },
    { "kind": "list", "each": "failed", "items": ["{{.name}}"] },
    { "kind": "button", "label": "Fix them", "say": "Fix the {{failed}} failing tests." }
  ]
}
```

## First start

1. **A folder.** Open one you have, or start in a new, empty `Argentum` folder in Documents.
   Nothing is saved and no command host runs until there is one, so the agent never works in
   the folder the app was started from. Android starts in the app's own folder.
2. **A model.** Connect a provider with a key, sign in with ChatGPT, or get a model that runs
   on this computer. A key goes straight to the system's credential store.
3. **Permissions.** What it may do without asking.
4. **Bring in.** MCP servers, skills and commands of other coding apps, if there are any.
5. **The look.**

Everything after the folder can be skipped, and Settings > General > Set up again opens the
questions once more. A project that already has a provider does not see them.

## Updates

Settings > General looks for an update only when you click. No tool, model or paired device
can start a step.

1. **Check for updates** reads the latest published release from GitHub.
2. **Download** fetches `argentum-harness.exe` and `SHA256SUMS.txt` from that release. Both
   must be https addresses on `github.com`, and a file that does not match its checksum is
   thrown away. A copy that is still named `Argentum.exe` cannot update itself. Install the
   new version with the MSI instead.
3. **Restart and update** moves the running program aside, puts the new one in its place and
   starts it. If a step fails, the version you had comes back.

Development builds and copies running from a `target` folder never replace themselves.

The checksum proves a file arrived intact. It does not prove who built it, because
the Windows files are not code signed. To check where a file was built, run
`gh attestation verify FILE --repo AG064/argentum` on it.

## Running beside another build

A database written by a newer build cannot be opened by an older one, and all builds
share one data folder by default. Set `ARGENTUM_DATA_DIR` to an absolute path to give
a build its own folder. Appearance, sessions, and provider profiles live there. API
keys stay in the operating system's credential store, which is shared.

## Pictures for contributors

The desktop app draws every page into a folder without showing a window. Its sample data is
made up.

```powershell
cd crates/argentum-desktop
cargo run --features pictures -- --pictures C:\temp\pictures
```

`scripts/docs-pictures.py` draws the pictures of the README and the documentation site the
same way. Both use the renderer of the app, on Windows only.
