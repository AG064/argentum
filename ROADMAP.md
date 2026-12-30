# Roadmap

What Argentum has today, and where it goes next. Plans can change, and nothing
here is a promise of a date.

See the [nonvisual delivery plan](docs/NONVISUAL_ROADMAP.md) for milestones from
0.1.8 to 0.2.0 and the conditions for eventual 1.0 and 2.0 releases.

## In 0.1.0

The first stable release, for Windows x64 and Android arm64:

- the desktop and Android apps, with optional modules and five themes;
- Argentum Genesis, the CLI, with chat, headless runs and a JSONL server;
- more than 40 provider presets, local models and an optional local model add-on;
- the project policy, approvals, guarded file changes, restore and recovery;
- goals with limits, and context compaction;
- pairing a phone with a computer to drive one from the other;
- replies that read in the order they happened: each step's thinking, the
  answer it wrote, then the tools it ran, each group at its own point, folded
  into a "Worked for" block above the final answer when the run finishes;
- steering notes that show in the chat with their state, approvals that show
  the full command, and shell failures that report why they failed;
- a rejected approval goes back to the agent as an answer, so it carries on with
  what it can do or tells you what was rejected;
- goal reports that say whether a goal is done, partly done, or needs your
  input;
- starting normally after a crash or a forced close, with no recovery command;
- opening another workspace in the same window, without restarting the app.

## In 0.1.5

The work first planned as 0.1.1 and 0.1.2 ships together in 0.1.5. There is no
separate 0.1.1 or 0.1.2 release.

- **Lighter requests:** shorter tool descriptions, and Git and Rust check tools
  offered only in a Git repository or a Cargo project. The built-in tool list
  is about a third smaller, and about half the size in a plain folder.
- **Faster compaction:** when a request fills 85% of the context window, older
  tool output is cut to its first lines with no model call, before the window
  is full. A request that no longer fits still gets the model summary.
- **Clearer diagnostics:** run details say why a run stopped, including for an
  approval or a question, and the tokens its compactions used. Usage totals
  include compaction.
- **Interface polish:** notices sit under the header instead of over the
  composer, Settings reads more plainly, Appearance keeps a history of
  interface changes with an Undo for each, and long session titles stop before
  their menu button.
- **Session list:** each session shows whether it is working, waiting for you
  or unread, and how many files it changed.
- **Android Back button:** Back closes menus, sheets, Settings, the drawer and a
  panel over the chat before it leaves the app.
- **Phone text fields:** server addresses, model names, paths and ids are not
  capitalized or corrected by the keyboard.
- **Dependencies:** jiff replaces the unmaintained chrono crate for local reply
  times.
- **Context sizes from provider lists:** a model's context size comes from a size
  set by hand, then the built-in table, then the provider's own model list when it
  reports one (OpenCode Go and Zen, OpenRouter, Venice, Chutes and others). A listed
  size sets the default budget too, so the warning "does not know how much this model
  can hold" appears only when no source gives a size. See `docs/PROVIDERS.md`.
- **Tool limits sized to the model:** the write limit (up to 1 MB) and the
  workspace search file limit grow with the active model's context window, and
  workspace search returns pages with a `next_file_offset` so a large search can
  be read in order. Line reads grow the same way (see below).
- **Long commands:** a shell command can keep running past its time limit in
  the background, under the same approval, and the agent checks on it or stops
  it later.
- **Larger reads:** a read of up to about 2,000 lines grows with the active
  model's context window (200 lines for a window of unknown size), and
  `tool-limits.json` can set the limit within those bounds. A line range too
  long for one result is kept, and `read_output` with its handle returns the
  rest, as it does for command output. The file's sha256 is shown, so an edit
  can still use it. Reads that fit one result, and explicit byte ranges, are
  returned as before.
- **Long argument-vector commands:** `execute_argv` takes the same `background`
  flag as shell commands, under the same approval, for up to 30 minutes, and
  the poll and cancel job tools apply to it.
- **Parallel reads:** when one model turn asks for several read-only calls (file
  reads, searches, listings and kept-output pages), they run at the same time,
  up to four at once, and their results go back in call order. Since 0.1.9 pages
  and web searches join them once their host is approved. Writes, commands, other
  web requests and anything that needs approval still run one at a time, in
  order, and every policy check runs before a read is queued. A cancelled run
  does not start the reads that are still waiting.
- **Tool limits from a file and the command line:** `tool-limits.json` in the
  data folder and `--tool-limit name=value` set the read, write and search
  limits. Values outside their range are refused, not clamped.
- **Limits page:** Settings > Limits shows the read, write and search limits
  and the project's run budget, and saves them. Tool limits go to
  `tool-limits.json` in the data folder, never the workspace, checked against
  the same ranges as the command line. Values given with `--tool-limit` are
  shown and win until the app closes. Monthly token limits stay in the Usage
  panel. No limit grants a permission.
- **Long output kept:** command, Git and folder-listing output past 32 KB is
  kept instead of cut. Folder listings are kept in the session's data area;
  command and Git output is kept in memory for the run only. Output that looks
  like a credential is never kept. The agent reads kept output in pages with
  `read_output`.
- **Plan:** the stages of the current task as the agent plans them, in the
  app's Plan module and in `argentum chat`.
- **Files panel:** browse the workspace's files, open one as text, and see the
  files this session wrote, from the side panel. Paired devices cannot use it.
- **Questions from the agent:** the agent can ask you a question, with choices,
  and the run waits: your answer is your next message.
- **Search in sessions:** find a sentence in past sessions, from a full-text
  index, with the matching words shown under the session.
- **Changes panel:** every file a session changed, across all of its runs.
- **Phone touch:** taller tap targets, the context share shown beside its ring,
  and fast swipes that always scroll a long session.
- **Run details for the agent:** the model that answered and why the run
  stopped.
- **Usage across restarts:** the context meter shows the latest reported use
  after the app opens again, in the app and in `argentum chat`.
- **Linux:** the desktop app and the CLI build and pass their tests on Linux
  x64 in CI, and the release workflow makes their files: tarballs and a `.deb`.
  macOS had files from 0.1.5 to 0.1.8. Commands run in their own process group, without the Windows
  job limits. Supplemental Rust checks, the local model add-on, desktop control
  and installing updates from the app stay Windows-only for now. See
  [the support matrix](docs/SUPPORT_MATRIX.md#linux).
- **Android checks in CI:** every pull request that touches the app runs it on
  an Android emulator: it opens, first run accepts a local server, Settings
  opens, Back closes Settings and the drawer, and a message reaches a local fake
  provider and its reply is shown.
- **Pull requests:** a GitHub Action (`action.yml`) that runs Argentum headless
  on a pull request, to review it read-only or to fix a failing check, and posts
  a comment or review suggestions. Changing files and pushing each need an
  explicit setting in the workflow file. See
  [Argentum on pull requests](docs/CI_PULL_REQUESTS.md).
- **Execution environment:** a plain description of what commands can reach on
  each platform, for the agent and in Settings > Permissions.
- **Tool output kept:** directory listings and file metadata stay available to
  the agent in later turns, shortened to their first and last lines. Command,
  shell and Git output stay private to the turn that made it.
- **Context breakdown:** what fills the context window, by part: messages,
  system prompt, tool descriptions, skills, project instructions and free
  space, with how much is left before compaction starts. Counts come from the
  usage each provider reports, and are marked as estimates until it does.
- **Account balances:** the Usage panel reads the balance of a DeepSeek or
  OpenRouter account when you ask, with the key you saved for it.
- **Spend limit:** a monthly token limit for each provider, which warns as it
  gets close and stops new requests when it is reached.
- **Dependencies:** argon2 0.6, chacha20poly1305 0.11, getrandom 0.4, base64
  0.23 and sha2 0.11, with every hash unchanged. Android Gradle plugin 9.5.2
  and Gradle 9.9.2, with their checksums in the Android build's dependency
  verification. Data stored by 0.1.0 stays readable.
- **No telemetry check:** CI fails if an analytics, telemetry or
  crash-reporting dependency or host appears, and `SECURITY.md` states the
  rule.
- **Coming from Claude Code, Codex or OpenCode:** `CLAUDE.md` and
  `CLAUDE.local.md` load next to `AGENTS.md` in each folder. `argentum import`,
  Settings > Tools and skills, and a notice after first-run setup list the MCP
  servers, skills and custom commands found in those agents' usual places, and
  import only what you tick. Servers are saved turned off without their secret
  values, skills keep no allowed tools, and nothing is overwritten. Importing
  grants no permission.
- **Project memory:** short notes kept for each project, added by the agent
  with its `remember` tool or by you, and shown, edited and deleted in
  Settings > Workspace and with `/memory` in `argentum chat`. They are stored
  with the project's data, not in the repository, and `/memory export` prints
  them for you to keep. The newest 4 KB go into each request as data that
  grants nothing, and a note that looks like it holds a secret is refused.
- **Agent modules:** optional capabilities for the agent, each off by default,
  each with its own switch in Settings > Capabilities that shows its permissions
  first, all built on one mechanism (`docs/AGENT_MODULES.md`). The first two:
  - **Web fetch:** the agent reads a web page as text. Each host asks first,
    redirects to another host ask again, and local network addresses are
    refused unless you allow them.
  - **Web search:** the agent searches through a SearXNG-compatible search
    address that you set. The search host asks first.
  - **Images in messages:** attach PNG or JPEG pictures to a message, from the
    composer on Windows or with `argentum run --image`, for a model that reads
    images. Pictures go only to the chosen provider with that message and are
    not saved in the session.
  - **MCP servers and skills:** the MCP client and portable skills are in the
    standard build on every platform, off by default, and each server is
    still activated by you. Local MCP programs run on Windows only; elsewhere
    MCP servers are reached over HTTPS. `argentum extensions import-draft`
    turns an MCP server found in Claude Code, Codex or OpenCode into a
    definition you review and activate; secret values are typed only at a
    masked prompt.
  - **Hooks:** your own commands before or after a tool, and at the start and
    end of a run. They are kept only in your settings and run under the same
    process limits as a shell command. Adding one is your yes to exactly that
    command. A before-tool hook that fails stops that tool call. Off by default;
    `argentum harness hook` lists, adds and removes them. Hook output reaches the
    model as untrusted data.
- **Model per task:** name tiers for a project, such as cheap or strong, with
  `/tiers` in `argentum chat`, and pick one for planning (a run's first
  request), editing (its later requests) and compaction summaries. Run details
  say which model each step used and why. A tier only picks the model: it never
  changes permissions, and only tiers on the provider a run already uses
  apply, so a step never sends the conversation to another provider. A tier's
  model is used only when its known context window holds the run's limits.

- **Run budgets:** the owner sets a token budget and a time budget for each
  project, with defaults of 10 million tokens and 2 hours. A run stops before
  its next request when one is reached, and says which. Prompts, model output
  and JSONL clients cannot change them. Cost budgets are not offered yet.
- **Retries you can see:** `argentum chat` and the Requests view show "Retrying
  in 12s, attempt 2 of 6". A provider's Retry-After is honored up to 2 minutes.
  A 429 that reports a spend, plan or quota limit is never retried.
- **At a usage limit:** a warning once a provider's rate-limit window is 10%
  left, and a stop before the next request when it is used up until a known
  reset, with the choices in `argentum chat`. The run does not wait on its own,
  and waiting keeps to the goal budgets, the spend limit and approvals. The
  desktop app offers the same choices above the composer: wait for the reset
  and continue, switch model, or stop.
- **One picker for model and thinking:** the model menu sets the thinking level
  for every model whose list reports levels: DeepSeek, OpenAI's GPT-5.6 models
  and ChatGPT models whose catalogue lists them. It asks whether a model choice
  is for this session or the new default, and shows the local runtime's
  hardware presets. A session's model is kept in memory until the session is
  archived, the default model or provider changes, or the app closes. It never
  changes permissions, and run details name the model each step used.
- **Drafts kept:** each session keeps its unsent text when you switch away and
  back, and text you clear without sending stays in a list of up to 20 that
  the Drafts chip brings back. Drafts are saved for the project on this
  computer, and any draft holding a key-shaped string is never saved.
- **Fallback model:** when a model is overloaded or retired, the run moves once
  to another model configured on the same provider, and run details say so.
  Switching model never changes permissions. Falling back to another provider
  is not offered.
- **Provider limits:** the requests and tokens left in a provider's rate-limit
  window, and when it resets, from the headers of replies you already receive.
  Shown in `argentum chat` after each reply. Kept in memory only; nothing is
  requested or sent. See `docs/PROVIDERS.md`.
- **Exact token counts:** OpenAI's own models are counted with their tokenizer,
  embedded in the build, for the serialized request. Other providers keep the
  byte-based estimate, labelled as one. See `docs/PROVIDERS.md`.
- **Prompt caching:** requests to Anthropic mark the stable start of the
  conversation for the provider's prompt cache, so repeated turns cost less
  and start faster. Cache hits that DeepSeek reports are counted in usage.
- **Local model presets:** ready settings for local models by hardware tier,
  with faster llama-server launch options and sampler defaults from each
  model's own documentation. Settings that do not work together are refused.

- **Model marketplace:** search GGUF models on Hugging Face from Settings, see
  each repository's quantizations with size, license and context length, and
  download one into the local model folder with resume, a disk space check
  and the SHA-256 Hugging Face publishes. An optional token for gated models
  stays in the system credential store. See `docs/LOCAL_MODEL_MARKETPLACE.md`.
- **Recommended for your hardware:** the marketplace reads this computer's
  memory and GPU locally and marks each quantization as fitting fully on the
  GPU, with offload, on the CPU, or not at all, with the launcher's own memory
  rules. Nothing about the computer is sent.
- **Reported speeds:** tokens per second for each quantization from a
  community table in this repository, reviewed by pull request. You can
  measure the running local model and share the result only by opening a
  prefilled GitHub issue yourself, after seeing every field. Argentum sends
  nothing.
- **Benchmarks before each release:** a long-session test that times request
  building, drawing, memory and startup, run without a window. See
  `docs/RELEASING.md`.
- **Faster long sessions:** the conversation shows its newest messages first and
  adds earlier ones as you scroll up, and streamed text is gathered between
  redraws instead of being copied for every chunk.
- **History pages from disk:** scrolling up reaches the first message of a
  session, including messages older than the newest 200, read a page at a time.
- **Cheaper long replies:** while a reply is streamed, only its newest part is
  parsed and rebuilt, and a message's row is built when it is first shown.
- **A bounded conversation:** at most 200 rows are built. Scrolling drops rows
  at the far end and brings them back, so a long session scrolls like a short
  one.
- **Storage:** reads use their own database connections beside the one that
  writes, and exporting a session reads it away from the interface thread.
- **Usage while you work:** the context meter shows how much context is left
  and how many tokens remain before compaction, and the line under a working
  run shows its time and tokens so far.
- **Session cost:** the Usage panel shows the session's tokens by model, cache
  hits, and a cost estimated from prices you type per model. Prices stay on
  this computer and are never fetched. See docs/PROVIDERS.md.
- **Status bar:** choose in Settings > Appearance what it shows: model,
  thinking level, context left, cost, provider limits and cache hits.

## Planned after 0.1.5

What 0.1.5 started on model use and speed, and what is left of it.

### Next 0.1.x releases

- **Fixes from testing 0.1.5 (#103):** keep the text of a failed run, no waiting
  after a failure, retry a broken reply stream, a clear reason for every failed
  run and refused tool call, compaction before the request size limit, output
  limits checked against the model, CLI reads while the app is open, and model
  lists that refresh.
- **Local models (#109):** an offer to install llama.cpp, Refresh that never
  blocks the screen, and per-model downloads with a fit estimate and progress.
  Strata as an optional engine for computers with a GPU is being looked at.
- **A choice of module per capability:** pick which module provides web search,
  web fetch, network requests or the local model engine, each with a card that
  shows its requirements, costs and caveats, and a Modules screen to browse and
  manage them (#105, #108). The agent is told which modules exist, including
  those that are off.
- **Agent programs:** use an agent program you already have, such as Claude
  Code, Antigravity, Gemini CLI or Copilot CLI, through its own sign-in, which
  Argentum never sees.
- **Inputs:** file attachments, voice input, and an easy way to find image input
  (#111).
- **Usage that refreshes itself (#112).**

### Model use

- **A model for side work:** a cheaper model of your choice writes compaction
  summaries. Done for summaries: set the summaries step with `/tiers` in
  `argentum chat`. The tier must be on the run's own provider, so a conversation
  never goes to another provider. If the side model's summary fails, the
  selected model summarizes instead, and the event log says why without the
  content. Usage is counted under the model that made the request. In the app,
  Settings, Providers, Models by task sets the model for the summaries, editing
  and planning steps from the provider in use, saved as the same tiers `/tiers`
  edits. Model-written session titles are opt-in: `/tier titles on` in
  `argentum chat` (off by default, and titles stay derived from the first
  prompt). After the first reply, a model writes the title from the first
  prompt and the first reply only, with no tools. It uses the Titles step
  (`/tier use titles NAME`) on the run's own provider, or the selected model
  when no tier is set. A failure keeps the prompt's title, and the event log
  says why without the content. A title the owner set by hand, or one changed
  while the request ran, is never replaced. In the app, the same setting is the
  Model-written session titles switch under Settings, Providers, Models by task.
- **Smaller requests:** done for providers whose API documents gzip request
  bodies (Cerebras and DeepInfra today). A request body of 32 KB or more is
  gzipped for those hosts only. If a host refuses it with HTTP 415 or 400, the
  request is sent again once, uncompressed, and that endpoint stays uncompressed
  for the rest of the process. Replies may be compressed too. Every other provider is
  sent as before.

### Speed

- **Only what is on screen:** the 200 loaded rows are all laid out, including
  those out of view. Known: a row that is dropped and brought back keeps what
  was opened in it, but not a text selection or keyboard focus.
- **Long replies:** a streamed reply still lays out and draws all of itself on
  each redraw.
- **Startup and idle:** opening the database and starting the host still run
  before the first session is shown. Idle work is unchanged.

## Planned for 0.2.0

- **Accessibility:** every control reachable by keyboard and named for screen
  readers on Windows and Android, visible focus everywhere, text that scales,
  contrast that meets WCAG 2.1 AA in every theme, and reduced motion respected.
- **Languages (built):** every text of the window and the phone in English, German
  and Russian, with the language chosen in Settings or taken from the system, and dates
  and numbers in the local format. No native speaker has read the translations yet.
- **Marketplace (built):** browse and install add-ons, such as modules, themes, skills and
  MCP servers, and local models from inside the app, with each item's source,
  permissions and checksum shown before it installs. `argentum market` does the same in a
  terminal.
- **Selecting reply text on a phone (built):** pick part of a reply with two handles,
  instead of copying the whole reply.
- **Checks on the phone (not started):** a way for the agent to run and verify its work on
  Android, as it can on Windows.
- **Undo for tools (built):** staging, commits, branches, worktrees and changes to Argentum
  itself are taken back with a click at the end of the run, `/undo` or `argentum session
  undo`. What Git wrote over is restored like any edited file. Commands, web requests and
  actions in other programs cannot be taken back, so they are not offered.
- **Interface redesign without Slint (built):** a new interface for desktop and phone.
  The desktop window is drawn with GPUI and the Android app with Jetpack Compose, both
  over one shared core. Text on Android is selected with two handles.
- **Fully customizable themes and interface (built):** your own colors, fonts, spacing and
  layout, and 23 themes, with glass that shows what is behind the window on Windows.
- **Computer use pointer (built):** the outline, the cursor and the note of what it does
  next have the accent color of the theme and the language of the app, and never cover
  the control they point at. On Windows and Android.
- **Agent-made widgets (built):** the agent makes small cards for the window, such as test
  results, a build or a checklist, that you can put in the sidebar, above the message
  box, in the side panel, in the status bar, on the new chat page or over the window.
  A command or page that one reads asks first.
- **The phone as an assistant:** the Android app has the same or similar functions as the
  PC app, and builds on phone use and simple voice toward an assistant you can talk to
  while it works in your apps.
- **New video:** a new product video made with the 0.2.0 interface.
- **Thinking levels for Claude (built):** the model menu offers them as it does for other
  models. The signed thinking blocks go back with the results of tools. A Claude
  model's context window, largest output and whether it reads pictures come from
  Anthropic's own model list.

Moved from 0.1.5, to keep 0.1.5 to a size that can be checked well:

- **Helpers:** the agent can hand part of a task to a helper with its own
  context window and budget, and gets back only the result. Done: the Helpers module,
  off until you turn it on. Helpers that read work side by side, and one that writes or
  runs commands works alone and asks like the agent does.
- **Rewind:** from any message, go back with its files and conversation, the
  conversation only, or the files only, then edit that prompt and send it again.
  Changes made by shell commands cannot be restored, and the menu says so.
- **Worktree per session (built):** a chat can work in a Git worktree of its own, so
  parallel chats in one repository do not collide. You choose it before the first message
  or for every new chat, bring the changes into the project with a click, and can take
  them back.
- **Language server diagnostics:** errors, types and symbols for the agent. Done: the Code
  checks module, off until you turn it on, with the language servers that are on your
  computer. Windows only so far.
- **Skills in the marketplace (built):** a public catalog the project publishes, with
  each skill's source, checksum and what it can do. No account and no
  telemetry; nothing installs without your approval, and installing grants
  nothing. Six skills of the project are in [`skills/`](skills/README.md) and part of the
  program. The Marketplace also offers skills that others publish, each pinned to one version
  and its checksum.
- **Plan and work models:** one model plans the task and another carries it
  out, beyond the model tiers in 0.1.5. Done: "Plan first" under the permissions,
  `/plan on` in `argentum chat` and `argentum run --plan` make messages that only
  read and answer with a plan. "Start work", `/plan go` or `argentum run --start-work`
  carries it out. The model for plans can be on another provider, which then receives
  the conversation. Only the owner can choose it.
- **Context control:** compact with a note on what to keep, summarize from or up
  to a chosen message, and set where compaction starts for each model. Done: "Summarize up
  to here" and "Summarize from here on" at every message of yours, with a note on what to
  keep in detail, an Undo that lets the model read the messages again, and a percentage for
  one model under Models. In the terminal `/compact`, on the command line
  `argentum compact` with `--note`, `--before`, `--from`, `--undo` and `--model-at`.
- **Recaps:** a short summary of a session without compacting it, and one when
  you come back to a session after time away. You can turn them off. Done: "Recap" in
  the chat's menu, `/recap` in `argentum chat` and `argentum session recap`. One comes by
  itself after 4 hours, or after the time you choose.
- **Side questions:** ask something quick that does not stay in the session. Done: "Side
  question" in the plus menu, `/btw` in `argentum chat` and `argentum session ask`.

## Planned for future builds

- **Computer use on Linux:** Windows and Android have it from 0.1.9.
- **More folders:** add more than one folder to a project or session.
- **A local model for Argentum:** a small local model trained for working in
  Argentum. Any training data comes only from use the owner chooses to share,
  and nothing is collected without that choice.
- **Browser:** a full web browser in the side panel, with normal pages and
  sign-in, in its own profile separate from your usual browser. The Page reader
  shows pages as text until then.
- **Browser use:** the agent opens and works in web pages, with the same
  approvals as other tools.
- **Longer sessions:** sessions that keep working well over many more turns
  before they need compaction.
- **Saved setups:** presets of model, thinking level, permission profile and
  instructions that you pick for a session in one click, such as a reviewer or
  a careful refactorer.
- **Android:** working with folders on shared storage, and a full shell and
  terminal for the agent, with Termux as one option.
- **Platforms:** Windows features on Linux (resource limits for
  commands, supplemental Rust checks, the local model add-on, installing
  updates from the app). macOS development stopped with 0.1.9.
- **Signing:** code-signed Windows releases.
- **More agent modules:** scheduled tasks, an approval reviewer that only
  suggests and never approves, a timeline of a run, and fork or replay of a
  session, each off by default and behind its own switch.
- **Terminal sessions:** long-running commands the agent can start, read and
  type into, such as a dev server or a test watcher.
- **Stronger verification:** checks that a verified file is not a link and is
  not changed while it is checked.
- **Notifications:** a notice on the desktop and the phone when a run finishes
  or an approval waits.
- **Benchmarks:** published results against other coding agents on public task sets.

More will be added as it is planned.

## Support the project

Argentum is free and stays free. Support pays for Windows code signing, a Google
Play listing and test devices:
[GitHub Sponsors](https://github.com/sponsors/AG064),
[Patreon](https://www.patreon.com/ag064) and [Ko-fi](https://ko-fi.com/ag064).

## Release process

How a release is built, checked and published is in
[docs/RELEASING.md](docs/RELEASING.md).
