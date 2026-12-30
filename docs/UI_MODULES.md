# Interface modules

## Shape of the interface

The core is always present and has no switch:

- the conversation and composer;
- the provider and model chooser;
- the approval prompt.

While a run works, the composer queues what you type and sends it when the run
finishes, up to 16 follow-ups. A failed or stopped run pauses the queue until you
choose Send next or Clear. Clear keeps the follow-ups in the Drafts list, where you can bring each one back to the message box or copy it. A steering note the run never took is kept there too. Steer adds your text to the running task at its next
model request instead. The note shows in the chat as your message with its state:
waiting for the next step, added to the run, or not added because the run ended
first. On a phone, the header shows when a run is working, a goal is paused, or an
approval is waiting.

While a run works, its reply reads in the order it happens: each model step's
thinking, then the answer that step wrote, then the tool calls it made, as one
collapsed group such as "Read 2 files" at the point where they ran. Each answer
is its own block. The line under the turn says what the run is doing, such as
"Running a command", and how long it has been working.

When the run finishes, everything before the final answer folds into one
working block, "Worked for 2m 5s", with the final answer below it. Opened, the
working block shows the same steps in the same order, each thinking block with
how long it took ("Thought for 6s"), and the files the run changed. A reply that
only thought before it answered shows its one thinking block without a working
block. Every new kind of step follows the same rule: it shows where it happened,
never gathered at the top. Replies saved before 0.1.0 keep their tool calls in
one list. A shell approval shows the full command that will run, with control
characters and direction overrides written out.

Everything else is optional. New projects start in the Standard profile: chats,
search, the context ring, reasoning, and a side panel that stays closed until it is
opened. Every part can be switched off by itself. Modules are harness surfaces
(`SurfaceId`).

| Module ID | Region | What it adds |
| --- | --- | --- |
| `sessions` | Sidebar | The chats, under the folder each one works in or by day (`chat_list`) |
| `context-meter` | Composer | A ring and the tokens used over the context window, such as 13.8k / 100k. Click it for used, free and the distance to compaction |
| `reasoning` | Message | Each step's provider reasoning in order with its answer, a one-line step summary, and changed files with diffs on each response |
| `goal` | Above composer | Session objective, state, progress against limits, Pause, Resume and Clear. Composer tasks run toward an active goal. The Goal tab in the side panel shows only while a goal is set |
| `command-palette` | Overlay | Ctrl+K search over commands, modules, themes, sessions |
| `status-bar` | Bottom | Workspace, run state, changed files, provider. Desktop only. Changed files opens the Changes tab, the provider opens the model chooser, and context, cost, limits and cache open the Usage tab |
| `changes` | Side panel | Files the agent changed, per-file diff, restore |
| `git` | Side panel | Working tree status and diff from Git |
| `browser` | Side panel | Reader-mode pages |
| `usage` | Side panel | Tokens reported per provider, and the latest request's context by part, in the same colours as the Requests tab |
| `plan` | Side panel | The agent's own plan for the current task. The tab shows once the agent has made a plan |
| `activity` | Side panel | A live list of requests, tools, approvals, and checks |
| `trajectory` | Side panel | The saved record of one session |
| `requests` | Side panel | Every model request in this session: when, how long, which endpoint, and what filled its context. Kept for this session only |

`terminal` and `preview` are listed in Settings as coming soon. `browser` shows
pages only while the Page reader module is on.

Module sets (`module_profile`) switch several at once: `focused` (shown as
Minimal), `standard`, `review`, `trace`, and `full` (shown as Everything). The
Interface tab of the Modules page shows what the chosen set includes.

The Modules page has three tabs. Browse lists every module with its access and a
search field. Installed holds the ones on this computer, with their switches and
Remove for the parts that can be removed. Interface holds the sets and the panels
in the table above. Installing never turns a module on, and turning one on always
shows what it can reach first. The llama.cpp runtime is on the same page.

Activity and Trajectory are filled by services of the same names under Settings > Modules. Turning either module on, by itself or with a set,
starts its service too. Both only read the session's own records.

Agent modules, which add tools for the agent such as Web fetch, are separate.
They are switched in Settings > Modules and described in
`docs/AGENT_MODULES.md`.

### Choose defaults for what the agent can do

In Settings > Permissions, choose Conversation for chat with all configurable
harness capabilities off, Observe to inspect workspace files, or Guided for
changes that require approval. These are execution presets, not layout sets.
Conversation is optional: existing projects keep their saved choice. It does
not change providers, clear messages, or guarantee an offline conversation.
Switching to a broader preset uses the existing local authorization flow.
Turning a tool on yourself makes a Custom set, which runs what is on without asking.
Turning one off never takes a question away. Turning a module on keeps the mode and its
questions. Full Access and Developer keep their name
when you change a tool. They have every tool of Argentum and of the modules that are on.
Choosing Guided, Supervised, Automatic, Developer or Full Access leaves the modules as
they are. The tool list in Settings > Permissions shows a module only while it is on.

## A module never grants authority

Turning a module on changes what is shown. The capability behind it is decided
separately, by the persisted project policy.

- The `git` module runs `git` only after a click, and only when
  the `git.read` capability allows it. Otherwise it explains the block and links
  to Permissions. Diff requests accept only paths from the last status.
- The `browser` module fetches only after a user action, and only when
  the `browser.reader` capability allows it. It is off by default.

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
message bubble style, and reduced motion.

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
  choice between the files that come with the app. The agent cannot mark first run
  complete, and it cannot reach updates.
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

## First run

1. On a desktop with no saved project, choose the project folder first: open a
   folder you have, start in a new, empty `Argentum` folder in Documents, or type
   a path. No command host runs and nothing is saved until a folder is chosen, so
   the agent never works in the folder the app was started from, such as its
   install folder. Settings > Workspace changes it later. Android starts in the
   app's own folder and skips this step.
2. Choose a provider from the catalog. The short list shows the providers that have
   been tested, local llama.cpp, and a custom server. "Show all providers" opens the
   rest. A provider that needs a key asks for it next. The key goes straight to the
   system credential store and the field is cleared. "Continue without a provider"
   skips this; you can add one later in Settings > Providers.
3. Optionally pick a module set or turn on modules one by one, or go straight to the
   conversation.

A workspace already using a provider skips steps 2 and 3.

## Updates

Updates live in Settings, not in a module. Only the person clicking can
start a step. No tool, model, or protocol client can reach it, and Argentum does not
contact GitHub in the background.

1. **Check for updates** reads the latest published release from GitHub.
2. **Download** fetches `argentum-harness.exe` and `SHA256SUMS.txt` from that release.
   A copy still named `Argentum.exe` (installed before the rename) cannot update itself;
   install the new version from the MSI instead. Assets must be https
   URLs on `github.com`, and a file that does not match its checksum is discarded.
3. **Install and restart** moves the running program aside, puts the new one in place,
   and starts it. If any step fails, the previous version is restored.

Development builds and copies running from a `target` folder never replace themselves.

The checksum proves a file arrived intact. It does not prove who built it, because
the Windows files are not code signed. To check where a file was built, run
`gh attestation verify FILE --repo AG064/argentum` on it.

## Running beside another build

A database written by a newer build cannot be opened by an older one, and all builds
share one data folder by default. Set `ARGENTUM_DATA_DIR` to an absolute path to give
a build its own folder. Appearance, sessions, and provider profiles live there. API
keys stay in the operating system's credential store, which is shared.

## Screenshots for contributors

`cargo run --features pictures -- --pictures OUT_DIR [NAME...]`, run in
`crates/argentum-desktop`, draws every state of the window to PNG with sample data and
without showing a window. It uses the renderer of the app, on Windows only.
