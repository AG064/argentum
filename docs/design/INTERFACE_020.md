<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# The 0.2.0 interface

Status: in progress, 2026-12-29. The direction is approved. `crates/argentum-desktop`
is the new window. It works with the runtime and is not part of any release yet. What
works is listed under "State of step 3".

Read with: `ROADMAP.md` (0.2.0 list), `docs/design/MODULE_CATEGORIES.md`
(Marketplace rules), `docs/ARGENTUM_DESIGN_SYSTEM.md`, `docs/WORKING_STREAM.md`,
`SECURITY.md`. This document changes no security rule.

## What is wrong today

- **It explains itself.** About 33 longer texts in the interface describe file
  names, internals or how a rule works. They belong in the guides.
- **Settings grew without a plan.** 14 pages in a window, with the same subject in
  several places: a module can be on Modules, Capabilities, Tools and skills, and
  Providers.
- **The working stream moves.** Text written before a tool call first shows below
  the working block, as if it were the answer, then jumps into the block. It
  happens once per model step, so a long run looks as if it repeats itself. The
  cause was confirmed by replaying a run. A small fix for the current interface
  is on this branch.
- **The interface state is one very large file.** `argentum-ui/src/lib.rs` has
  about 13,900 lines and mixes what happened in a run with how it is drawn. This
  is why the stream bug could exist and why Android and the CLI need their own
  versions of the same logic.
- **The toolkit limits the text.** Slint 1.x cannot select formatted text across
  blocks, and shows one cursor instead of two handles on Android.

## What stays

The look: near black, silver and one red. The message box, the context ring and
the calm motion. The themes. The runtime, tools, policy, store and CLI.

## Rules

1. Nothing moves while a run works. A step stays where it first appeared.
2. A module that is off adds nothing to the interface.
3. Every setting is defined once. The settings pages, search, command palette,
   CLI, Android and the agent all read the same list.
4. The agent may change settings that are marked as open to it, after the
   approval that the policy asks for. It can never change permissions, limits,
   keys, paired devices or modules. This is checked in the runtime, not in the
   interface.
5. Every change can be undone, and shows who made it.
6. Approvals and access reviews use fixed colours that no theme can change, never
   take the focus and never block typing.
7. Every part is optional, except the conversation, the message box and approval
   questions.
8. The interface never explains itself. See "Words" below.
9. Every element has a reason to be there. If nobody would miss it, it goes.

### Words

- A label says what a thing is. If it needs an explanation, the label is wrong.
- A second line is allowed only where a wrong choice costs money, sends data out or
  cannot be undone, or where it is the value itself, such as a file size.
- Never shown: file names of our own settings, crate or schema names, how a rule is
  enforced, why the design is the way it is, praise, slogans.
- An error says what happened and offers the next action as a button.
- Longer help is on the help site. The app has one entry for it: General, search
  and F1.

### Numbers

- A number never stands alone. Next to it stand its name, its unit and the time it
  counts: "Tokens 612k, read and written", "Last 7 days", "31% of limit", "$18.40
  left", "128k context".
- Where a list has one unit for all its numbers, the unit stands once, at the right end
  of its title: "Messages, tokens each takes".
- The same number looks the same everywhere, on both apps and in the terminal.
- What has no price says "No price", and a sum without it says so. A model on this
  computer is "Free".
- A chart has the value of its highest mark, a legend when it has two colors, and labels
  only where they fit. What stands under the pointer or the finger is told in a full
  line above or below it.
- Models are called by their short names. The full name is a tooltip, and is shown in
  the list when two would look the same.

### Look

- Settings that belong together share one raised panel, with thin lines between
  rows. A row has no box of its own. Outside the settings a box is only for something
  acted on as a whole: an approval, the changed files, a theme tile.
- Every control in a row ends at the same edge. A value that can be typed stands in a
  box, or between two buttons, or at the end of a slider.
- Red only for the main action, the current plan step and removal. A chosen item or
  a switch that is on is silver.
- Movement only for work in progress, and for things that open. While a run works, a
  thin light travels along the edge of the message box. It stands still when
  reduced motion is on.
- A dot means "needs you" and nothing else. No dots for "online" or "ready".
- No gradients on text, no glow, no sparkles, no emoji, no decorative icons.

### Icons

One set, Lucide, drawn at one size and line width. One meaning for each icon, also
on the phone and on the help site. An icon without a visible label has a name for
screen readers and a tooltip. Two have no Lucide drawing: the thinking level is
three bars, and Argentum itself is the logo.

| Icon | Means | Icon | Means |
| --- | --- | --- | --- |
| square-pen | New chat | shield-check | Permission |
| search | Search | gauge | Limits |
| boxes | Marketplace | target | Goal |
| settings | Settings | clock | Waiting to be sent |
| folder, file | Folder, file | message-circle-question | Side question |
| file-diff | Edited file | text-quote | Quote |
| terminal | Command | git-fork | Continue in a new chat |
| globe | Network | git-branch | Git branch |
| cpu | Model | undo | Go back |
| book-open | Skill | pencil | Edit or rename |
| plug | MCP server | align-left | Recap |
| volume, mic | Read aloud, talk | external-link | Opens in the browser |
| message-circle | A chat, in the search | eye, eye-off | The model reads a message, or not |
| download | Save to a file | refresh | Load or try again |
| layout-dashboard | Widgets | arrow-right-left | Web requests; move to another place |
| git-merge | Bring changes into the project | code | Code checks |
| fold-vertical | One summary for messages | ellipsis | More for this |
| play | Go on with a goal | pause | Pause a goal |
| circle-question-mark | A question of the agent | chevron-up, chevron-down | Fold and open |

`scripts/validate-icon-system.ps1` checks that every icon is recorded, unchanged and used.

## Layout

| Place | Content |
| --- | --- |
| Title bar | Argentum at the left: its menu holds Search, Marketplace, Settings and opening a folder. Beside it the button for the list. At the right the side panel and the window's own buttons. While the list is folded away, the chats stand here as tabs |
| List of chats | New chat, pinned chats, then the chats under the folder they work in, widgets, what is used of the plan and the month. The open chat flows into the page. One at work says in a second line what it does |
| First start | One question a page, with a picture of the window beside it that fills in |
| Conversation | Messages, one folded line for finished work, changed files, a line where older messages were summarized |
| Above the message box | One row each, only when there is something: goal, plan, limit reached or provider problem, approval, messages waiting to be sent, recap, widgets. Each row starts with the icon of its kind, so a widget is never taken for a part of Argentum |
| Message box | What the next message needs: add, the model with its thinking level, dictate, and one button that talks, sends or stops |
| Under the message box | One quiet line for what holds for the whole chat: at the left the folder and the branch it works in, at the right Plan first while it is on, permissions, figures for who wants them, the context ring |
| Side panel | Work, Changes, Files, Context. Closed until asked for. Reader appears only while the Page reader is on, Widgets only while one stands there |
| Phone | The same parts. The list is a drawer, the panel fills the screen, controls are at least 48 dp |

The side panel goes from 10 tabs to 4.

### The message box

One button stands at the end. With nothing written it talks, with text or a file it
sends, and while a run works it stops. It never changes its place. Enter in an empty box
does nothing. For half a second after the button changed, a press neither opens the
microphone nor stops a run, because it was meant for what stood there before. Without the
voice module the button only sends.

The box shows the model that gets the next message. While a plan comes first and another
model makes the plans, that model is shown, and the list then changes the model for
plans.

Models have a short name there: the family, the version and the size, without the build
date, the kind of file and who offers it. "DeepSeek-V4.1-Flash-1017" is "V4.1 Flash"
beside the mark of its maker and "DeepSeek V4.1 Flash" where there is no mark, as in the
terminal. A name that cannot be shortened safely stays whole, and so do two names that
would become the same. The list and the tip show the full name.

A model carries the mark of who made it and a provider its own, in the color of the text
beside it. A provider gets its mark only at its own address, so another server cannot
borrow a known name. Without a mark, a server stands beside a provider and a chip beside
this computer.

### Where a chat works

In a project with a Git repository a new chat shows where it will work: "Project folder",
or "New worktree", a copy on a branch of its own. The first message makes the copy, with
the project as it is at that moment, and from then on the chip names the branch. A chat
that works in the project's folder shows nothing, because that is what everybody expects.

The menu of the chip has the four things that can be done: bring the changes into the
project, take them back, open the folder, and remove it. Bringing says how many files
came and offers Undo. Removing asks first, because files that Git ignores are deleted. The
branch stays, and the next message makes the folder again.

Chats with a worktree carry the branch mark in the sidebar. Files, Git and the search in
the panel are always those of the open chat. Projects in the settings says where new chats
work and lists the worktrees.

### What a run changed

After the answer stands one card with everything that the run changed. The files come
first, with Restore and Review for all of them. Then one row for each other action that
can be taken back: a commit, a new branch or worktree, a switch to another branch, staging
that is not committed yet, and a change to Argentum itself. Undo takes that one action
back, and the row then says so. Staging is part of the commit that follows it and gets a
row only when that commit was undone.

Undo never loses what came later. When a commit was pushed, a branch has new commits, a
worktree holds files that are in no commit (ignored ones too), or a setting was changed
again, everything stays and one sentence says why. Commands, web
requests, notes and actions in other programs have no row, because Argentum cannot take
them back.

### Widgets

The agent describes a widget and Argentum draws it, so every widget has the look of the
window and none can imitate a part of it. An approval of a widget uses the same fixed
colors as every other approval. Six places take widgets: the sidebar, a row above the
message box that opens, a tab of the side panel, one figure in the status bar, the new
chat page, and over the window. While one is carried, each place shows a dashed outline
with its name, and nothing else moves. How they work is in `docs/UI_MODULES.md`.

### Where every current action goes

The interface before had 217 actions (`callback` in `ui/workbench/state.slint`, version 0.1.10).
Each has a place:

| Place | Actions | What they do |
| --- | --- | --- |
| First start | 3 | Folder, provider or own server, finish |
| Sidebar and search | 14 | New, find, pin, rename, archive, export, continue in a new chat, commands |
| Projects | 5 | Open, choose and check the folder |
| Message box | 20 | Send, stop, drafts, attachments, skills, model, thinking, mode, voice |
| Above the message box | 12 | Waiting messages, steering a run, limits, approvals |
| Goal | 11 | Set, limits, what counts as done, pause, work until the checks pass, confirm, report |
| Conversation | 19 | Copy, quote, ask on the side, send again, read aloud, older messages, latest message, tables, summarize up to or from a message, undo a summary, hide a message from the model |
| Panel, Work | 6 | Plan, time, steps, requests and cost of a run |
| Panel, Changes | 7 | Differences, restore, recovery, Git |
| Panel, Files | 3 | Browse and preview |
| Panel, Context | 4 | What fills it, summarize, leave messages out |
| Panel, Reader | 5 | A web page as text: address, back, forward, load again |
| General | 10 | Updates, problem report, bring in, changes with undo |
| Appearance | 10 | Theme, size, density, corners, side, what is shown, status bar |
| Models | 18 | Models by task, titles, providers, keys, context size, budgets |
| Models, Local models | 14 | Start, stop, fine tuning, speed, Hugging Face token |
| Agent | 20 | Instructions, memory, corrections, checks, voice |
| Permissions | 6 | Every tool, standing approvals |
| Usage and limits | 11 | Limits, currency, sources, prices |
| Devices | 6 | Pair, connect, forget |
| Marketplace | 13 | Find, get, choose a variant, remove, computer use |

Four have none: three open or ask Android, and one fetched the list of reported speeds,
which has no entry yet. A test holds this list, so an action cannot be lost on the way
(`crates/argentum-desktop/src/tests/moved.rs`).

## Settings: 14 pages become 7

| New page | Takes over from |
| --- | --- |
| General | Updates, About, Diagnostics (as a page inside), Workspace, language |
| Appearance | Appearance, the interface part of Modules ("What is shown"), theme editor |
| Models | Providers, models by task, context and compaction |
| Agent | Verification, Tools and skills, memory, instructions, helpers, voice |
| Permissions | Permissions, and the policy part of Capabilities |
| Usage and limits | Usage, Limits, usage sources, prices |
| Devices | Devices |

Modules, local models, skills and MCP servers are found, installed and updated in
the Marketplace. Before the old pages go, a test compares every current setting
with the new list, so none is lost.

The settings live in the main window, not in a second one. Settings opens them,
`Ctrl ,` too, and Escape goes back one step at a time. Search shows the settings
themselves, so they can be changed without opening their page. What is removed can be
taken back from the message that says so, and General has a list of recent changes with
who made each. A group that counts for one project shows the project's name.

A setting appears only when it does something. These wait for their function:
notifications, update channel, hands-free voice, and a monthly limit in money. Today's
monthly limits are in tokens for each provider, and the page shows them that way.

Helpers are a module. Their page in the Marketplace says what they do and what they can
reach, and their two settings are in Models, under "For each task": the model they use and
how many work at the same time. The settings show only while the module is on. A model of
another provider reads what the helpers read, and the row says so. In the chat, a helper
is one line with its task, its time and its result. Opened, it shows its own steps and its
answer, so the steps of helpers that work side by side never mix.

"What is shown" has three sets, Minimal, Standard and Everything, and each part can
still be switched on its own. Standard is what a new project starts with: everything but
the status bar.

**Permissions.** The eight modes and their meaning do not change. The page shows the
four that form a scale: Observe, Guided, Automatic, Full access. Supervised,
Verification and Developer are under "More modes". Custom appears when a tool
differs from the chosen mode.

**Approving a command.** Three buttons: "Allow once", "Always allow" and "Deny".
"Always allow" remembers this exact command for this project. The arrow beside it
offers two choices before the same button:

- What: this command, or any command with the same program and first word, such as
  any `cargo test`.
- Where: this run, this chat, this project, or everywhere.

On a phone the time is chosen first, in one row: "Once", "This run", "This chat",
"Always". Once is chosen when a question comes. A line under the row says what the
choice covers, with a warning sign where that is more than this one command, and the
button repeats the choice: "Allow once", "Allow in this chat".

**Approving a change to files.** The question shows the change itself: each file with
its added and removed lines, worked out from the very bytes that are written after a yes.
Long lines wrap, so nothing hides at the side. Characters nobody can see, such as those
that turn a line around, are written out. A question holds the first 16 KB of each file
and 400 lines, and says where it shows only the start. A file that is not text is named
with what happens to it. The change is part of the question and is not stored. The window,
the phone and the terminal show the same.

A standing approval names what it covers, and the runtime checks exactly that. The
wider form is new in the runtime, so it needs its own record type, tests and a
security review before the button exists:

- It compares separate arguments, never a line of shell text.
- It is not offered for shells, for interpreters that take code as an argument, for
  joined, redirected or substituted commands, or for commands that delete, publish
  or change permissions. Those can only be remembered exactly.
- Only the owner can choose it, never the agent, a paired device or a script.

**Always allowed.** Standing approvals are not one long list:

- Grouped by where they count: this chat, this project, every project, then other
  projects, which start closed.
- Inside a place, commands of the same program share one row that opens.
- Each shows when it was last used and how often. Search and filters by commands,
  websites, files, and "Unused" for those not used for a month.
- Revoke one, all of a program, all of a place, or all that a filter shows. Undo is
  offered each time.

Last use and count are new and are stored only on this computer.

State: the pages, the grouping, search, filters, revoking and undo exist in the new
window with sample data. The runtime does not have the wider form yet.

## Themes

There are 23, all in the program, so choosing one downloads nothing. Argentum, Silver,
Obsidian, Graphite and Ember are ours. Liquid Glass and Mica come in dark and light.
The others are the colors people already know from their editor: Catppuccin, Tokyo
Night, Dracula, Nord, One Dark, Gruvbox, Rosé Pine, Everforest, Kanagawa, Solarized and
GitHub Light. Their makers are named on the page of each theme in the Marketplace and in
`third-party/README.md`.

A theme is colors and three choices, and the owner can change each of them alone:

| Choice | Values |
| --- | --- |
| Panels | Solid, Frosted (what is behind is blurred), Glass (it is also bent at the edge) |
| Background | Plain, Colors (soft light around the accent), Desktop (Windows 11 mixes in the wallpaper) |
| Window parts | Joined: the page is one sheet that the open chat flows into, and list and bar lie on the ground around it. Or Separate cards |

Rules:

- Glass is for what lies over something else: the sidebar, the side panel, the message
  box, menus, dialogs. What is read stays on the page: messages, code, tables, rows of
  settings. Glass never stands on glass, except a menu that is open for a moment.
- The pane holds back what is too bright or too dark behind it. A test tries every theme
  with white, black and the strongest colors behind every kind of pane: text keeps
  4.5 to 1, quiet text 3 to 1. Without anything behind it, text is at WCAG 2.1 AA.
- The chat runs under the message box and dissolves there, and at the edge of the title bar.
- A page that is joined with its chat must be told from the list: a test holds the two apart
  in every theme.
- Blur and the desktop need our renderer, which is for Windows. Elsewhere the same themes
  have solid panels, and the choices that would do nothing are not shown.
- An approval keeps its own fixed colors and is never glass.

The owner can also pick a background, text and accent color, a font, corners and
density. The remaining colors are worked out from those three. A theme is values only.
It cannot contain code, addresses or pictures, and it cannot change approval colors.

## Marketplace

One place for modules, skills, MCP servers, local models and themes, with Discover
and Installed. The rules in `MODULE_CATEGORIES.md` apply, with one change to
updates, which its rule 4 now says too:

- Getting something never turns it on. Turning it on gives no permission by itself.
- Each item shows its source, licence, price, version, checksum and what it can
  reach before it is turned on.
- An update that asks for more access is not put in until it is reviewed. The old
  version goes on until then.
- The number of updates shows only on the Installed tab.

0.2.0 ships with items the project itself checks. The first catalog is built into
the app, so opening the Marketplace contacts nobody. A catalog that is fetched, and
items from other publishers, are a separate later decision because they add a
network host and a review duty.

**Discover** starts with what suits the open project, and says why. Below it stand
modules, MCP servers, skills, models and themes. A theme is shown as the window in
its colours, a model with its size and how it fits this computer. Search is local.
Hugging Face is asked only by a button that names it.

**One page for each item.** What it does, its variants with their prices or sizes,
what it can reach, its details, and one main action. The question before turning it
on repeats what it can reach, asks for a key where one is needed, and names what is
turned on with it. The keyboard starts on Cancel or in the field, never on the yes.

**Installed** has updates on top. "Update all" takes only those that can do no more
than before. A module that is part of Argentum shows here only while it is on.

**Taking back.** Removing something, turning off a module that others need, and
using a theme can each be undone. Another variant can be downloaded while the first
one works. A key is never shown again, only replaced or removed.

**No silent replacement.** If the chosen model is removed or its engine is off, the
message box asks for another one. It never sends a message to a different model.

State: all of this works in the new window, and `argentum market` does the same in a
terminal. The items, sizes, checksums and prices were checked on December 25, 2026.
Programs of your own and local models work on Windows only. Servers that need a sign-in
page are not supported yet.

## First start

It opens by itself where nothing was chosen yet, and never again after that. Settings >
General > Set up again brings it back.

| Page | What it asks |
| --- | --- |
| Folder | Open a project folder, or start in a new one under Documents |
| Model | ChatGPT plan, a model on this computer, or a key for a provider |
| Permissions | One of the four modes. Full access needs a second yes |
| Other apps | Servers, skills and commands from Claude Code, Codex and OpenCode. Left out when there are none |
| Look | Theme, text size, how much is shown |

- Every page but the folder can be skipped. What was skipped is offered again where it
  is needed: a row above the message box says that no model can answer and how to change
  that.
- The picture beside the questions is the window in small. What is not chosen yet is a
  grey bar, and each answer takes its place. It shows what the chosen mode asks for.
- A model that downloads does not hold anyone up. The row above the message box shows
  how far it is and then offers to start it.
- The model offered for this computer is the first tested one that fits its graphics
  memory, or the smallest that runs at all.
- Other apps' settings are only read, on this computer, and nothing of them is brought
  in without the button. What is brought in is off.

`argentum setup` asks the same in a terminal.

## Files, skills and text that was not sent

- Files come from the plus beside the message box, by dropping them on the window or by
  pasting. Copied text always stays text, also when a picture of it was copied along.
- They stand above the text as tiles with their name, kind and size. A click shows the
  whole file. A file that no model can read is refused at once, with the reason.
- Pictures need the Images module and a model that reads them. A row above the message
  box says what is missing and offers it. The message is not sent before that.
- "/" at the start of a message lists the skills. Arrows choose, Enter takes one, Escape
  leaves the text as it is. A chosen skill counts for one message.
- Text that was not sent stays with its chat, also after a restart. Text that looks like
  a key is not stored. Text that was cleared can be taken back from the plus.
- A message with files or a skill waits for the end of a run, because a run only takes
  text.

## Search

Ctrl K opens it from anywhere. It finds chats by name, settings, Marketplace items,
skills, projects and actions, and from the second letter on chats by what was said in
them. Everything is searched on this computer. With nothing written it lists the last
chats and the most used actions. The arrows mark, Enter opens, Escape goes back to the
text that was being written.

## Help site

Tutorials live outside the app, on the site that is already built from `docs/site`
and checked in CI. It keeps its rules: nothing loaded from other hosts, no
tracking.

- **Layout:** pages on the left, one topic per page in the middle, "On this page"
  on the right, search with Ctrl K, light and dark. On a phone, one column with a
  menu.
- **Get started:** Quickstart with a tab for each system, from download to a first
  change in five minutes.
- **Guides, one task each:** choose a model, run a local model, permissions, goals,
  long chats, Marketplace, connect GitHub, web search, voice, computer control, pair
  a phone, make a theme, bring in from Claude Code or Codex.
- **Automation:** command line, JSONL server.
- **Reference:** every setting, generated from the settings list, so it cannot go
  out of date. Every command. Keyboard shortcuts.
- **Help:** troubleshooting, security, what is new in each version.

Every guide starts with what you get, uses numbered steps, shows real pictures from
`ui_snapshot`, and ends with what to do next. The build fails on a missing page,
link or picture.

Hosting on GitHub Pages is prepared but off. Turning it on is the owner's
decision. `ag064.eu/argentum` can link to it or serve the same files.

### What stays from the 0.1 look

The first browser mockup was calmer than today's app but also flatter. The window
brings back what made the current look good:

- The metal logo and the question on the start page.
- Frames for code and tables, with the language, a copy button and colours.
- Light from above on raised surfaces, and soft shadows under what floats.
- Red means one thing: something runs, or a line was removed. Selected text is silver.
- New steps glide in once. Nothing else moves except the mark of a running task.

## Replacing Slint

"Native" can mean two things. Drawing with the system's own controls would need a
separate interface for Windows and for Linux. The recommendation is native Rust
code that draws on the graphics card, one codebase for both, as the Zed editor
does.

| Option | For | Against |
| --- | --- | --- |
| **GPUI 0.3** | Built for a text-heavy desktop app. Text selection across blocks, long lists, input methods, screen reader support through AccessKit, headless tests. Apache-2.0 | Changes often before 1.0. Needs a newer Rust than the pinned 1.98.0 (1.101.0 works, 1.99.1 does not). No supported Android. Open issues for screen readers and right-to-left text |
| Everything ourselves | Fewest packages | Window handling, text shaping, input methods, screen reader support and drawing for two systems would be our work, for years, before the first feature |
| egui | Simple and mature | Redrawn as a whole each frame, harder to give this look and text quality |
| Xilem and Masonry | Good design, strong text and accessibility base | Still early, few finished controls |
| iced | Stable model | Weaker rich text and accessibility |
| WinUI through windows-reactor | Real Windows controls | Windows only, so Linux needs a second interface |

Recommended:

- **Windows and Linux:** GPUI for the window, text and drawing. Every control, layout
  and colour is ours. No component kit: it would add packages and someone else's look.
- **Android:** Jetpack Compose over the same Rust core. It gives system text
  selection with two handles, TalkBack and the system keyboard, which are on the
  0.2.0 list.
- **Shared:** a new crate, `argentum-view`, with no toolkit in it.

The cost: two sets of screens to draw. The shared crate keeps that to drawing only.

Packages on Windows, counted the same way: the whole new window needs 259, Slint alone
258. Of the names in the new window, 60 are not in today's app. A component kit would
have added about 45 more.

### `argentum-view`

- **Turn state.** A pure function from run events to an ordered list of steps, by
  run and step identity. Steps are added or changed in place, never moved. The same
  events always give the same result, also after a reload in the middle of a run.
- **Settings list.** Name, words for search, type, range, default, who may change
  it, and where it is stored.
- **Marketplace items.** Cards, access and the difference between two versions.
- **Theme values** and the contrast check.
- **Words.** Every text comes from a language file.

## Languages

The window speaks English, German and Russian. It follows the language of the system
until another one is chosen in General. The agent can change it like the rest of the look,
and the change can be undone. An open window changes at once, and a draft in the message
box stays as it was typed.

- Numbers, dates, amounts of money and plural forms follow the language. An amount can be
  typed the way it is shown.
- Search in the settings finds a setting by its name in the language of the window and in
  English.
- Names stay as they are: models, providers, themes, programs, files. So does what a
  person, a model, a tool or a server wrote.
- An approval shows the exact command, address or change. Only the words around it are
  translated. Of a step in another app, such as `press Save`, the first word is said in the
  language of the window, and what it names or types stays to the letter.
- The core speaks English, as the command line does. The window translates the sentences
  of the core that it knows and shows every other one as it came. Rare errors of a
  provider, of Git or of the system therefore stay English.
- The setting is about the window only. The command line has no appearance settings, and
  the language of the answers is up to the model and your instructions.

The English text in the code is the key of its translation, in
`crates/argentum-view/languages/`. A test fails when a text has no translation, has one
that nothing uses, or loses a value such as `{name}`. Another test draws every page of the
sample in each language and fails when a text of ours stays English.

To add a language: a file with every text, an entry in `Language` in
`crates/argentum-view/src/say.rs` with its plural rule and number format, and an entry in
`UiLanguage` in the domain crate. The tests list what is missing. No native speaker has
checked the German and Russian texts yet, so corrections are welcome.

## Steps

Each step ends with something that can be tried. Steps 1 to 7 are built: the new window
is the desktop app, the Android app draws the same core with Compose, and Slint is gone.
Step 7 was checked on an emulated phone, not yet on a real one.

| Step | Result | Done when |
| --- | --- | --- |
| 1. Prove the toolkit | A small window with the real chat, theme and message box | All gates below pass |
| 2. Shared state | `argentum-view` with turn state and the settings list, used first by the CLI and the current app | Replayed runs give the same steps in both. No setting missing |
| 3. Conversation | Sidebar, chat, message box, approvals with "Always allow", side panel in GPUI | A full day of work without the old interface |
| 4. Settings and themes | The 7 pages, search, undo, theme editor, "What is shown", changes by the agent | Every setting works from the page, the CLI and the agent |
| 5. Marketplace | Discover, Installed, access and update review, search modules | The acceptance test in `MODULE_CATEGORIES.md` 7.4 |
| 6. Switch over | GPUI is the shipped desktop app. Slint is removed from it | Release gates in `ROADMAP.md` |
| 7. Android | Compose screens with the same functions, two-handle selection, larger voice and phone use | Checked on a phone |
| 8. Finish | Languages, accessibility pass, the new video, guides for everything new | 0.2.0 release gates |

The new look of the help site does not depend on the toolkit and can be done at any
time. Its pictures and texts change with steps 3 to 7.

### Gates for step 1

| Gate | Passes when |
| --- | --- |
| Text | Selecting and copying across paragraphs, lists, tables and code |
| Input | Typing with an input method, and Russian and Estonian keyboards |
| Screen reader | Narrator reads messages, buttons and approvals |
| Tests | Pictures and clicks without showing a window or taking the focus |
| Speed | A 10,000 message session scrolls smoothly. Memory and start time are not worse than 0.1.10 on the same computer |
| Build | Rust upgrade passes all current tests, licences pass `cargo deny`, and build time is acceptable |
| Graphics | Works without a dedicated graphics card, and says so plainly when it cannot |

State on 2026-12-25, on one Windows computer:

| Gate | State |
| --- | --- |
| Text | Passed in tests: paragraphs, code and tables, forwards, backwards, by word and block |
| Input | Russian, Estonian, joined emoji and an input method pass in tests. Not tried by hand with a real keyboard layout |
| Screen reader | The tree Windows gets holds messages, steps, buttons and the whole question. On every page of the settings and the Marketplace each control has a name, a kind and its value. The page behind a question is still read, because the toolkit cannot mark a question as modal. Not listened to with Narrator |
| Tests | Passed. Pictures come from a window that is never shown, clicks and keys from tests with their own clipboard |
| Speed | Optimized build, three runs: 10,000 messages open in 25 to 33 ms, a frame while scrolling takes 1.8 to 1.9 ms to prepare and 4.9 ms at most, 96 to 99 MB. The first frame comes 34 to 134 ms after the window is asked for. Not yet compared with 0.1.10 on the same computer |
| Build | Licences, sources and advisories pass. The newer Rust is used only in `crates/argentum-desktop`, which is a workspace of its own for that reason |
| Graphics | Not checked without a dedicated card |

The checks that run online cover the window as well: format, lint and its tests on
Windows.

If text, input or screen reader fails and cannot be fixed within the step, the
second choice is Xilem, and the shared crate is unaffected.

### State of step 3

The window works with the runtime. It opens the project that was open last. Started with
`--sample` it shows samples and needs no data. The runtime has
threads of its own, so the window never waits for it.

| Part | State |
| --- | --- |
| Projects | Choose a folder, change between projects, start again after a problem |
| Chats | List with pinned and archived ones, rename, older messages as they are scrolled to, several at work side by side |
| A run | Steps as they happen, stop, add to the run, a message for after it, try again |
| Plan | Above the message box, only while there is one |
| Questions of the agent | One after the other on the message box, up to four at a time: answers with numbers, one's own words, or skip. It folds to one line, survives a restart, and never takes the focus |
| Approvals | Allow once, always, for the run or the chat, deny. A command that is cut says so and gets no lasting yes |
| Mode, model, thinking | From the message box. A mode that asks nothing needs a second click |
| Context ring | From the counts the provider reports |
| Look | Appearance and Your theme are stored |
| Settings, Marketplace, first start | Every page works with the runtime |
| Voice | Dictate, talk, read aloud, a voice of your own |
| Search, files, skills, drafts | As described above |
| Side panel | Work, Changes, Files and Context. A run or a file goes back after a question |
| Summaries | A mark in the chat opens the summary, and the messages stay |
| Goal | One line on the message box: the goal, how much is used, and what can be done now. `/goal` and what should be reached starts at once and without a limit. The Add menu and the search open the page with limits and checks |
| Going back | A sent message is edited in the message box. The row above it says how many messages and which files go back, and one click returns them |
| Left out | The Context tab lists the messages by size. The model no longer reads one that is left out, and it stays in the chat |
| Another chat | Goes on from any answer. A line in it names the chat it came from |
| Recap | Where the chat stands, from the menu of the chat or the search, and by itself after time away. It stands above the message box until the next message, and the model never reads it |
| Selected text | A small bar offers to quote it, ask about it on the side, quote it in a new chat, or copy it |
| Side question | A card over the chat, from the Add menu, the search or `Ctrl ;`. The chat stays as it is, also while a run works |
| Status bar | Off until asked for. In the line under the message box: context left, cost, share from the cache, and what the provider still allows |
| Plan first | A switch under the permissions. The next messages only read and answer with a plan. "Start work" carries it out with the usual permissions. Another model can make the plans |
| Limits | The foot of the sidebar shows a plan's allowances, this month and the balance, where the provider says them |
| Widgets | Made by the agent, carried to any of six places, listed under Appearance. A command or page asks first |

Only one Argentum can use the data at a time. Without
a window, such as with a graphics driver that refuses it, a box of the system says so.

Not carried over: versions 0.1.0 to 0.1.10 took the MiniMax key out of the `secrets.env`
of the versions before 0.1.0 when they started for the first time after one of them. The
new window's first start asks for the folder and the provider instead.

Checked with a stand-in model on this computer: messages, commands with an approval,
stop, two chats at once, another project, a restart, and closing in the middle of a run.
One test goes through the whole window: a click sends the message, another allows the
command. Not yet checked: a day of work, a real provider, and Linux.

### State of step 6

The release builds the window as the desktop program for Windows and Linux. It keeps the
file name `argentum-harness`, which updates from the app look for, so 0.1.10 updates to it
like to any other version. The settings, chats and approvals it had stay.

The window draws its own title bar. Every control in the bar takes its own presses, and
the rest of the bar moves the window. On Linux with Wayland the system draws no frame at
all, so the window also draws its shadow and takes hold at its edges there
(`crates/argentum-desktop/src/frame.rs`). `--pictures FOLDER bar` asks a real, hidden
window on Windows whether its bar works.

The interface before is gone, with `crates/argentum-app`, `crates/argentum-ui`, `ui/` and
the copy of Slint's window code. The window stays a workspace of its own, because GPUI
needs a newer Rust than the rest.

## Where every 0.2.0 item goes

| Roadmap item | Step |
| --- | --- |
| Interface without Slint | 1, 3, 6, 7 |
| Customizable themes and interface | 4 |
| Marketplace, skills in it | 5 |
| Accessibility | Gate in 1, then every step, checked in 8 |
| Languages | Words in 2, translations in 8 |
| Selecting text on a phone, the phone as an assistant, checks on the phone | 7 |
| Rewind, undo for tools, recaps, side questions, context control | 3 for the interface, with their runtime work |
| Helpers, worktree per session, plan and work models | 4 for the settings, with their runtime work |
| Language server diagnostics | 5, as a module |
| Thinking levels for Claude | Runtime work, not tied to a step |
| Computer use pointer and note of what it plans | 3, in theme colours, never over the thing it points at |
| New video | 8, made with the finished interface |

The runtime items are large. If 0.2.0 grows too big to check well, helpers,
language server diagnostics and undo for tools are the first to move to 0.2.1.

## Risks

- **GPUI changes.** Pin exact versions and keep GPUI types out of `argentum-view`.
- **Two interfaces for a while.** No new features go into Slint after step 2, only
  fixes.
- **New dependencies.** GPUI brings 60 packages the current app does not have, and
  Slint's go away in step 6. No component kit.
- **Agent changes settings.** The list says who may change what, and the runtime
  refuses the rest. This change gets a security review.
- **Wider approvals.** A rule that matches more than the owner expects is worse than
  asking again. It starts narrow, and each program that gets the wider form has a
  test.
