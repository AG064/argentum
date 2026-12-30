# Command-line guide

This guide covers day-to-day use of the `argentum` command on Windows: configuring a
provider, chatting, running tasks, inspecting results, and the JSON output that scripts
can rely on. For the list of commands that a build supports, run `argentum --help` or
`argentum commands`.

The `argentum-genesis-desktop-control` download adds extensions and Windows desktop
control. See [Extensions and browser](EXTENSIONS_BROWSER.md). Installing an extension
never approves running it, and a default build does not start any.

In the examples, `$exe`, `$ws` and `$db` are absolute paths you choose: the program, the
project folder (the workspace) and the database file.

```powershell
$exe = 'C:\path\to\argentum.exe'
$ws = 'C:\path\to\project'
$db = 'C:\path\to\argentum.sqlite3'
```

Use the same workspace and database for every command on a project. The folder you run
the command from is not the model's workspace.

`setup --database` remembers the workspace in a file beside that database, named after it
with `.workspace.json` added. The workspace saved for the desktop app is left as it is.

## Configure a provider

```powershell
& $exe setup --workspace $ws --database $db
& $exe provider list --workspace $ws --database $db
& $exe provider models PROFILE_ID --workspace $ws --database $db
& $exe provider model PROFILE_ID --model EXACT_MODEL_ID --workspace $ws --database $db
& $exe provider select PROFILE_ID --workspace $ws --database $db
& $exe provider budget PROFILE_ID --limits TOTAL,INPUT,MAX_OUTPUT,REQUESTED_OUTPUT,UNCERTAINTY --workspace $ws --database $db
& $exe status --workspace $ws --database $db --json
```

`provider models` asks the provider for its model list. It does not run a model, but it
does use the network, so skip it if you work offline. `provider refresh` is the same
command under the name the app's Refresh button uses. The CLI keeps no model cache, so
each call asks the provider. Each model line shows the build the provider publishes:
`released` is its release date and `build` is its canonical ID. A repointed model ID
shows its new build here.

When the provider's list prices a model at zero, the line ends with `[free]`, and free
models are listed first, with a note that free models have daily request limits and that some
free providers may keep prompts. `--free` shows only free models. A model whose list says it
cannot call tools ends with `[no tools]`. The JSON output keeps the provider's order and adds
`free` and `supports_tools` where the provider's list gives them. OpenRouter is the provider
that lists prices today. See [PROVIDERS.md](PROVIDERS.md).

While the desktop app or another Argentum host has the database open, `provider models`
still lists the provider's models. It then runs read-only: it prints a line saying so,
and it saves nothing. The JSON output has `"read_only": true`. `provider refresh` and
the other commands that change the database are refused in that case, with the message
`another writable Argentum host owns this database`. Refresh the list in the app instead.

`provider usage [PROFILE_ID]` shows what a provider reports about usage: allowance windows
(for OpenCode Go the 5-hour, weekly and monthly ones; the percent used and when each resets, or
that the limit is reached), an account balance, or both. It supports OpenCode Go, DeepSeek,
OpenRouter, Moonshot, SiliconFlow, Novita, Vercel AI Gateway and the MiniMax coding plan, each
asked on its own official host with the profile's saved key, only when you run it. It saves
nothing, so it also works while the desktop app owns the database. A custom endpoint is never
asked, and a profile or key with nothing to show prints that. Without a PROFILE_ID it shows
only your custom usage sources. It always reads and prints every custom usage source too.

With `--json` the output is `{"provider_id", "available", "windows": [{"kind", "label",
"short_label", "percent", "limited", "resets_at_unix_seconds"}], "balance": {"remaining",
"detail", "short", "lines"} or null, "sources": [{"id", "label", "windows", "balance",
"error"}]}`. A window's `kind` is `session`, `weekly`, `monthly` or `other`. In the terminal
chat the footer shows the windows on one line, for example `5h 42% · wk 18% · mo 6%`, then
`bal $12.40` and your custom sources when they fit, and updates after each run.

`usage source list`, `usage source add LABEL URL [--key-stdin]` and `usage source remove
ID_OR_LABEL` manage your custom usage sources (see `docs/PROVIDERS.md` for the reply format).
`add` counts as approved network use for that one address. When `--key-stdin` is given, the
key is read from standard input and saved in the secure store, never taken from an argument.
Without it the source has no key. `list` shows each source's id (`usage-1` to `usage-8`),
name and address, and whether a key is saved. These commands change settings, so they need
the database like other settings commands.

Every model needs a token budget before it can run. For a model whose context limit is
built into Argentum, the budget is set from that limit automatically, unless you already
saved one. If the provider's model list reports a context size and there is no built-in
limit, Argentum sets the budget from that size. A budget you set by hand always wins.
DeepSeek models use 1,000,000 tokens and MiniMax M2.x models use 204,800. For any other
model, set the budget yourself with `provider budget`. The five values are the
total context, the input limit, the maximum output, the requested output, and a margin for
counting error. Argentum checks the maximum output against the output limit the provider's
model list gives, when the list gives one (OpenCode Go and Zen do). A larger maximum is refused
with `output_limit_above_model_maximum`, and nothing is sent. Other numbers are not checked
against the provider, so use the limits from your provider's documentation. A budget belongs
to one profile, model and endpoint. If you change the model, set the budget again.

`argentum context --json` shows how full the next request is against each bound: the token
budget (`context_tokens`), the request history in bytes (`history_bytes`) and the number of
messages (`history_messages`), in `limits`. `closest_limit` names the one nearest its bound.
Compaction starts at 80 percent of the token budget, or the percentage saved with
`argentum compact --at PERCENT --json`, and at 85 percent of a byte or message bound. The byte
and message bounds grow with the model's window above 131,072 input tokens.
`argentum compact --model-at PERCENT --json` saves a percentage for the model in use, and
`--model-at off` removes it.

`argentum compact --json` summarizes the older messages of the active session. `--note TEXT`
says what to keep in detail. `--before RUN_ID` summarizes everything before a message, and
`--from RUN_ID` that message and everything after it. `argentum compact --undo --json` lets
the model read the messages of the last summary again.

`status` checks local configuration only. It does not contact the provider.

## Providers

`provider presets` lists the built-in providers, and `provider presets --json` adds a
`tested` field. `provider add PRESET_ID` creates a profile from a preset. The full list,
with addresses, default models and key variables, is in [Providers](PROVIDERS.md).

```powershell
& $exe provider presets --workspace $ws --database $db
& $exe provider add anthropic --workspace $ws --database $db
& $exe provider credential set anthropic --workspace $ws --database $db
```

`provider credential set` reads the key from standard input. You can also set the
environment variable listed for the provider. A key is only sent to its own provider's
address. Never put a key in a command line.

`provider credential clear PROFILE` removes the stored key for a profile. In an
interactive terminal it asks you to type the profile id or `y` first. Add `--yes` to skip
the question, which scripts and `--json` need. Without `--yes`, a command that is not
interactive refuses with `invalid_argument` and removes nothing. The command says whether
a key was removed or none was stored. With `--json`, the result has `provider_id`,
`configured` (always false) and `removed`.

When the selected profile is ready for coding, `provider list`, `provider add`,
`provider select` and `provider model` say so. A profile that runs on this computer prints
"Local coding configuration ready". A hosted profile prints "Provider ready", or, when its
API key is not saved yet, says so and how to add it. None of these messages means the
provider was contacted.

Two presets work a little differently:

- Anthropic uses its native Messages API. Tools, approvals and output limits work the same
  as with other providers. The limits of each model come from Anthropic's model list, so
  you do not set them.
- Azure OpenAI has no default address. Save the profile with your own endpoint. The model
  is your deployment name. Keys are only sent to HTTPS hosts under `openai.azure.com`,
  `services.ai.azure.com` or `cognitiveservices.azure.com`, with the `/openai/v1/` path.

```powershell
& $exe provider save azure-openai --label "Azure OpenAI" --kind openai-compatible --endpoint https://NAME.openai.azure.com/openai/v1/ --model DEPLOYMENT_NAME --workspace $ws --database $db
```

DeepSeek, OpenCode Go and OpenRouter are tested with Argentum. The app lists the other providers on
its Testing tab.

A new setup asks before it changes anything. Check the effective policy with
`permissions list` before you select another profile. Nothing the model writes can grant
approval or widen the policy.

## Chat and tasks

```powershell
& $exe chat --workspace $ws --database $db
& $exe run --prompt 'Your task and its requirements' --workspace $ws --database $db --json
& $exe verification list --workspace $ws --database $db
```

`run` also takes `--file PATH`, repeatable, to attach text, code, PDF or picture files to the task, and `--image PATH` for pictures. A picture is turned upright and shrunk to at most 2000 px before it is sent. See [Attaching files](FILE_ATTACHMENTS.md) for the kinds, limits and refusals. `--file` cannot be combined with `--skill`, `--goal` or `--final-result`.

In chat:

- `/help` lists the session commands: `/new`, `/fork`, `/back [N]`, `/bring-back`,
  `/btw QUESTION`, `/goal`, `/skip`, `/plan`, `/recap`, `/undo`, `/worktree`, `/widgets`, `/code`, `/sessions`, `/resume SESSION_ID`, `/queue`, `/steer TEXT`, `/stop`, `/retry` and `/quit`.
- `/back` takes your last message and everything after it back and puts its text in the
  composer, so you can change it and send it again. `/back 3` does the same with the third
  last message. Files stay as they are. `/bring-back` undoes it, also after you sent something
  else, and doing it again returns to the newer messages. Nothing is deleted.
- `/btw QUESTION` asks on the side. The model answers from the session, also while a run
  works, but it uses no tools, and neither the question nor the answer becomes part of the
  session. The next `/btw` knows the ones before it. `/btw stop` ends an answer. The tokens
  count like any other request.
- `/goal TEXT` works until something is reached, run after run and without a limit. `/goal`
  alone shows how far it is, and `/goal pause`, `/goal resume`, `/goal confirm` and `/goal
  clear` do what they say. The line above the composer shows the goal and what comes next.
  Esc or `/stop` pauses it. See [Goals](GOAL_ACCOUNTING.md#start-with-goal).
- When the agent asks something, a card stands above the composer. Type the number of an
  answer, several numbers where more than one can be right, or your own answer. With more
  than one question, the next one follows, and Left and Right turn between them. `/skip`
  leaves one to the agent, and Esc closes the card. Your next message then answers it.
- `/plan on` makes the next messages only plan: the model reads, but changes no file, runs no
  command and uses nothing outside the workspace, whatever the permissions allow. Send more
  messages to change the plan. `/plan go` ends the planning and carries the plan out with your
  usual permissions, and `/plan off` ends it without doing anything. The footer says `plan
  first` while it is on.
- `/recap` writes in a few sentences where the session stands. The model reads the last
  messages for it. The recap does not become part of the session, and its tokens count like
  any other request. One also comes by itself when you return to a session after 4 hours, if
  the provider that wrote the last reply is still the selected one. `/recap 1`, `/recap 4`
  and `/recap 24` set that time in hours, and `/recap off` turns it off.
- `/undo` lists what the agent did in Git or changed in Argentum, the newest first, and
  `/undo N` takes one of these back: staging, a commit, a new branch or worktree, a switch to
  another branch, a change to the interface, to sessions, or to models and what the agent may
  use. Files keep their content. It is refused, with the reason, when something came after it
  that would be lost, such as a later commit, a push, or files in a worktree that are in no
  commit. Commands, web requests and actions in
  other programs cannot be taken back.
- `/worktree on` before the first message lets the session work in a Git worktree of its
  own. `/worktree` says where it works, `/worktree bring` brings its changes into the
  project, and `/worktree take-back` takes them out again. See
  [Sessions in a worktree](#sessions-in-a-worktree).
- `/widgets` lists the widgets that the agent or you made, and `/widgets ID` prints what one
  shows now. A command or a page that a widget wants to read is shown first and runs only
  after `/widgets allow ID`. `argentum widgets` does the same outside a chat, and
  `argentum widgets set FILE` keeps one you wrote yourself. See
  [Widgets](UI_MODULES.md#widgets).
- `/providers`, `/models`, `/setup`, `/context`, `/tools`, `/verification` and `/sessions`
  open selectable panels. `/changes` reviews recorded changes and verification.
- `/thinking off`, `/thinking low`, `/thinking high` and `/thinking max` set how much the
  model reasons. The composer offers the levels the selected model supports. For a model whose
  support Argentum cannot tell, it offers Low, Medium and High, and `max` is sent as `high`.
  See the Thinking levels section of `docs/PROVIDERS.md`.
- `/compact [NOTE]` replaces the older messages with one summary for the model. The words
  after it say what to keep in detail, for example `/compact keep the API names`.
  `/compact to N` summarizes everything before one of your messages, and `/compact from N`
  that message and everything after it. 1 is your last message, 2 the one before. Both take a
  note too. The session keeps every message, and `/compact undo` lets the model read the
  messages of the last summary again. A summary uses the selected model and can cost money.
  `/compact deactivate` turns the summary off without calling a model.
- `/compact at 70` sets the percentage of the context window at which sessions of this
  project are summarized. `/compact model 60` sets it for the model this session uses, and
  `/compact model off` goes back to that of the project.
- `/steer TEXT` applies your text to the active run at its next request.
- `/live` sends each phrase you speak as you finish it, as a new message or as a note to the
  active run. Say "stop" to end the run and use `/live` again to close the microphone. It needs
  the Voice input module and works on Windows only.
- `/attach PATH...` attaches files to your next message. Put quotes around a path that has
  spaces. Ctrl+V or Alt+V attaches files or a picture you copied (Alt+V is the one to use in
  Windows Terminal and WSL, which keep Ctrl+V for text). Dragging a picture into the terminal
  attaches it; any other file pasted or dragged stays as text, so a path is never turned into
  file contents by accident (use `/attach` for that). The files show as chips above the composer, such as
  `[Image #1 screenshot.png 340 KB] [File #2 main.rs 2 KB]`, marked `preparing` until they are
  ready. Backspace on an empty composer removes the last chip, `/detach N` removes chip N
  and `/detach` removes all. Enter sends the message with its files. A message with only
  files is sent with a short default request. Attachments are not available in local text-only
  chat, and `/steer` is refused while files are pending.
- `/memory` lists the project's memory notes. `/memory add TEXT`, `/memory edit N TEXT` and
  `/memory delete N` change them, and `/memory export` prints them as Markdown. Notes are
  stored with the project's data, not in the repository, and a note that looks like it holds
  a secret is refused.
- `/tiers` shows the project's model tiers. `/tier add NAME MODEL [PROFILE]` and
  `/tier remove NAME` change them, and `/tier use planning|editing|summaries NAME|selected`
  picks the tier for a step. A tier only picks the model on the provider the run already
  uses; it never changes permissions. Run details show which model each step used.
- `/tier plans MODEL [PROFILE]` makes another model write the plans of `/plan`, also one of
  another provider. That provider then receives the session's messages. `/tier plans selected`
  goes back to the session's own model.
- `/tier titles on` lets a model write session titles, and `/tier titles off` goes back to
  titles from the first prompt. It is off by default. The desktop app has the same setting
  under Settings, Providers.
- `/queue` shows prompts waiting behind the active run. `/queue continue` and
  `/queue discard` resume or drop them. A failed or cancelled run pauses the queue.
- Esc closes a panel without sending your draft. During a run, Esc or `/stop` cancels the
  run and waits for its work to finish. Do not kill the process to cancel.

Search returns limited selections of a project. A read returns the content, the byte range,
how much of the file it covered, and the file's SHA-256. An edit must give the SHA-256 it
observed. If the file changed, the edit is rejected, and the model has to read again and
submit a new edit.

The fixed Rust verification runners are `cargo-fmt-check`, `cargo-check-locked`,
`cargo-test-locked` and `cargo-clippy-strict`. A passing result is tied to the source it
checked. If the source changes, the result is out of date. After a restart, only the
result records that were saved are available. See [Native delivery](NATIVE_DELIVERY.md)
for goals that run to completion.

The model's `check_rust` tool is off by default. It runs model-written Rust tests against a
single Rust library project, inside a restricted Windows process. It does not support
multi-crate workspaces, custom build scripts or arbitrary dependencies. A temporary folder
or Cargo's offline mode is not a sandbox, so do not use this tool to run shell commands.
To turn it on, run `harness capability verification.supplemental-rust enable`.

### Helpers

The agent can hand parts of a task to helpers, for example "read these three crates and
say how each one stores its settings". A helper gets a brief instead of the conversation,
works on it with a context of its own and gives back one answer, so the chat stays short.
Its answer is a lead for the agent and no proof.

A helper can do no more than the agent itself. It has the same permissions, and it asks
you where the agent would ask. It only reads, unless the agent starts it to change
something. Helpers that read work side by side, up to three at once. Helpers that change
something work one at a time, and so do helpers with a model on this computer.

Helpers are a module and off at first. Full access does not turn them on.

```powershell
argentum harness module helpers enable
argentum harness module-setting helpers at-once=2
argentum harness module-setting helpers model=openrouter/z-ai/glm-5
```

`at-once` is a number from 1 to 4. `model` is a saved provider and one of its models.
Without it, helpers use the model of the chat. A model of another provider reads the
brief and everything its helpers read. In `argentum chat` the module is under `/tools`.
Only you can turn it on, at a terminal, never from `--json`, `--non-interactive` or a
script.

A run can start eight helpers. A helper that reads can make 16 requests and 40 tool
calls, one that works 32 and 80, and each can use 400,000 tokens. At a limit it answers
with what it has and says what is missing. Every request counts for your usage and
limits, and stopping the run stops its helpers. A helper cannot start helpers.

### Code checks

With the Code checks module the agent asks a language server what an editor would show you:
errors, warnings, types, and where a name is used. That is quicker than a build. It is off at
first, and Windows only so far.

```powershell
argentum harness module code-checks enable
argentum harness code-servers
```

The second command lists the languages (Rust, TypeScript and JavaScript, Python, Go, C and
C++), and for each one whether its server is on this computer or where to get it. In
`argentum chat`, `/code` shows the same list. Argentum installs none of them.

A language server is a program with the access of your account. rust-analyzer, for example,
builds the project and runs its build scripts. So each one asks before it starts. It then
stays for the next question and ends after 15 minutes without one.

### Sessions in a worktree

In a Git repository a session can work in a worktree of its own: a copy of the project
beside it, on a branch of its own. So two sessions never write to the same files, and your
own files stay as they are until you bring the changes in.

- `argentum run --worktree --prompt TEXT` begins such a session. In `argentum chat` it is
  `/worktree on` before the first message, and `/worktree always` for every new session.
  `/worktree never` ends that. In the window it is the choice under the message box, and
  Settings has the same choice for new chats under Projects.
- The first message makes the worktree in the folder `PROJECT.worktrees`. It starts with the
  project as it is then, with changes that are in no commit and with new files. Files that
  Git ignores, such as installed packages, are not copied.
- `argentum session worktree SESSION_ID bring`, or `/worktree bring`, writes the changes into
  the project, also when they are in no commit. Your branch, your commits and what you
  staged stay as they are. Where you and the session changed the same lines, the files are
  named and nothing is written.
- `take-back` takes the changes out of the project again, unless you changed these files
  since.
- `remove` deletes the folder. The branch and its changes stay, and the next message makes
  the folder again. Files that Git ignores are deleted.
- `argentum session worktree` lists the sessions with a worktree and where they are.

File tools, commands and Git work in the worktree. MCP servers, skills and widgets still work
in the folder of the project. Bringing, taking back and removing are your actions: the agent
cannot do them, and outside the chat they ask at a terminal.

## Inspect and recover

```powershell
& $exe changes page --run-id RUN_UUID --limit 64 --workspace $ws --database $db --json
& $exe diagnostics RUN_UUID --workspace $ws --database $db --json
& $exe recovery inspect --database $db --json
```

`changes` and `diagnostics` read saved records. They show what happened in a run, not the
current state of your files. A change page covers one run, and the output says when
records are missing, filtered or cut off. Restoring a change needs your exact approval,
and Argentum first checks that the file still matches what the change left behind.

A run that changed no files is a valid run. `changes list RUN` and `changes page --run-id
RUN` print an empty list for it. They report `not_found` only when the run is unknown to
this project.

In goal output, `--json` shows timestamps as RFC 3339 strings, such as
`2026-11-13T18:04:05.123Z`. The saved format is unchanged. `goal attest` is accepted only
for a goal whose criteria require owner attestation (`goal criteria
--owner-attestation-required`). For any other goal it fails with `invalid_argument`.

`verification approve` takes a project runner (`project:ID`). The fixed runners
(`cargo-fmt-check`, `cargo-check-locked`, `cargo-test-locked` and `cargo-clippy-strict`)
need no approval, and approving one fails with `invalid_argument`.

After a crash or a forced close, the desktop and Android apps recover by themselves on
the next start, once they have proven the previous copy is gone. The CLI does not take
over by itself. If the writable session was truly abandoned, close any other Argentum
windows and follow the recovery command that `--help` and `recovery inspect` show. Review uncertain work before you
resume. Usage that could not be counted stays marked unknown. Never delete the database,
clear grants or copy the database to remove a hold.

## Headless use and isolation

To run Argentum on GitHub pull requests, use the action described in
[Argentum on pull requests](CI_PULL_REQUESTS.md).

`serve` speaks JSON Lines on standard input and output. It is not a network service and has
no sign-in, so treat whatever is connected to it as untrusted, and do not expose it
remotely. An action that needs a new approval fails with `approval_required`. There is no
auto-approve switch. Approve in an interactive session.

A request line that is not valid JSON gets an `invalid_json` error. A line that is valid
JSON but has an unknown field, an unsupported type or the wrong shape gets an
`invalid_request` error. Both are recoverable and the server keeps reading.

`--isolated` runs with the workspace and database paths you give and ignores saved and
environment provider credentials and the local runtime. It does not change the saved
workspace. It is not a filesystem sandbox: the workspace policy still decides what the
agent can touch. Use a separate database for evaluations.

`--isolated` needs absolute `--workspace` and `--database` paths. Commands that do not run
the agent or read provider settings do not accept it: `commands`, `workspace`, `recovery`,
`device`, `accounting`, `session export` and `terminal-diagnostic`. Run those without it,
with an explicit `--database` where they take one.

## Doctor

```powershell
& $exe doctor --workspace $ws --database $db --json
& $exe doctor --workspace $ws --database $db --json --probe-local
```

`doctor` is read-only. It opens an existing database without changing it and reports the
saved workspace, provider, harness and recovery state, the fixed verification runners and
the features compiled into the build. It starts no model or provider connection and reads
no credential. A missing database is reported, not created.

`--probe-local` adds checks for the optional browser and desktop features. It looks at
local files and the configured browser cache. It does not run Node, npm, a browser or any
other program, and it uses no network. Without it, `local_probe` is `null`.

The JSON report has these fields:

- `schema_version`: `1`.
- `command`: `doctor`.
- `ok` and `healthy`: true only when every required check passes.
- `ready`: true only when required and advisory checks all pass.
- `checks`: an ordered list. Each entry has `id`, `required`, `ok` and `detail`.
- `local_probe`: the local report, or `null`.
- `local_runtime`: whether the optional llama.cpp runtime is installed
  (`installed`), whether Argentum offers a build for this platform (`installable`),
  and the command that installs it (`install_command`). The text report prints one line:
  when it is missing it says so and names `argentum local install-runtime`. The runtime is
  optional, so a missing one never changes `healthy`, `ready` or the exit code.

Required checks: `database_exists`, `database_openable`, `schema_current`,
`schema_columns`. `schema_columns` fails when a database at the expected schema
version lacks a column that recovery reads, such as `event_log.run_id`.

Advisory checks: `workspace_exists`, `workspace_initialized`, `provider_ready`,
`harness_configured`, `recovery_clear`.

`local_probe` is one object, not a list of checks. It has `node_path`, `node_present`,
`browser_definition_present`, `chromium_present`, `desktop_feature` and
`artifact_feature`, the file reports `adapter`, `adapter_package`, `package_lock` and
`configuration`, the module reports `playwright` and `playwright_core`, the
`browser_cache` report, and `next_actions`, a list of suggested next steps. A missing
browser definition shows up as `false` with a next step, not as an error. The probe never
changes `healthy` or the exit code.

The exit code is `0` only when all required checks pass. The full report is printed first,
including with `--json`. A failed advisory check leaves the exit code at `0` and sets
`ready` to false.

## Marketplace

`argentum market` lists, adds and removes the same modules, MCP servers, skills and models
as the Marketplace of the app. Servers and skills belong to one project, so run it in the
project folder or pass `--workspace`.

```powershell
& $exe market search documentation
& $exe market show context7
& $exe market add context7
& $exe market list
```

- `market search` reads the built-in list and contacts nobody. With `--huggingface` it looks
  for GGUF models on Hugging Face.
- `market add` shows where an item comes from and what it can reach, asks for a yes, and
  turns it on. A server is contacted once to read its tools. A model is downloaded and
  compared with its published checksum.
- `market add-server NAME ADDRESS` adds your own MCP server. For a program put it after
  `--`: `argentum market add-server Files -- npx -y @scope/server C:\data`. A program gets
  its key in a variable that you name: `--key API_KEY`.
- `market add-skill FOLDER` copies a folder with a `SKILL.md` into the project.
- `market tools ID --without write,delete` hides tools of a server from the agent. Each use
  of the others still follows the access mode of the project.
- `market key ID` saves another key, and `--remove` deletes it. Keys are typed at a masked
  prompt and kept in the credential store of the system.

Adding, turning on and entering keys need a person at a terminal. A script or an agent that
runs these commands gets an error, and nothing changes. `list`, `search`, `show` and `tools`
take `--json`.

## Local models

The llama.cpp runtime and each model quantization are separate, optional downloads. Nothing
downloads unless you run the command that downloads it, and each command shows its source,
size, checks and destination first. The files, pins and checks are the same as in the
desktop app's Settings > Providers (see `docs/LOCAL_MODEL_ADDON.md`).

```powershell
& $exe local status [--json]
& $exe local install-runtime [--yes]
& $exe local models [--json]
& $exe local search WORDS
& $exe local download OWNER/NAME [FILE_OR_QUANTIZATION] [--yes]
& $exe local use [MODEL_FILE] [--context 32K]
& $exe local download MODEL_ID [--yes]
```

- `local status` says whether the runtime is installed. When it is not, it prints its
  download size and `argentum local install-runtime`.
- `local search` searches Hugging Face for GGUF models. `local download OWNER/NAME` lists a
  model's files, and with a file or quantization shows the review and downloads it.
- `local use` lists the downloaded models. With a file name it selects that model for the
  workspace. It starts nothing: `chat` asks before it starts the model.
- `local models` lists every model and quantization with its size, how it would run on
  this computer, and whether it is installed. The fit comes from the memory and GPU that
  Windows reports, read locally and never sent: `Fits on GPU`, `Needs offload`, `CPU only`
  or `Too large`. The rule is printed under the list.
- `local install-runtime` shows the build it chose and why (for example a Vulkan build for
  an NVIDIA, AMD or Intel GPU, which needs no CUDA install), its size, what it needs, the
  official `github.com/ggml-org/llama.cpp` release address, the pinned SHA-256, and the
  folder it goes to. It checks the publisher's signed attestation and the archive, and
  extracts nothing into system folders. It runs no installer and changes no PATH or
  registry entry.
- `local download MODEL_ID` does the same for one model file set, using the id from
  `local models`, such as `Qwen3.5-4B-Q4_K_M.gguf`. It refuses a model marked `Too large`.

Both download commands ask `Start this download now? [y/N]` on a terminal. Without a
terminal they do nothing and exit with `2`, unless you pass `--yes`, which is your
confirmation. Progress is one line with a percentage that updates in place on a terminal
(a line every 10 percent otherwise). Press Ctrl+C to cancel: the transfer stops, the
partial file is removed, and nothing is counted as installed. A failed or cancelled
download can simply be run again. Exit codes: `0` done, `1` failed, `2` not confirmed,
`130` cancelled.

While a local model is loaded, `argentum chat` shows at the bottom how much RAM it uses,
such as `5.2 GB in RAM`. `/model` unloads it, and so does leaving Argentum. See
[Local model add-on](LOCAL_MODEL_ADDON.md#while-a-model-is-loaded).

## JSON errors

When a command that accepts `--json` fails, it prints exactly one JSON object on standard
output. Without `--json`, the error is a one-line `argentum: ...` message on standard
error.

```json
{
  "schema_version": 1,
  "ok": false,
  "command": "desktop inspect",
  "error": {
    "code": "invalid_argument",
    "message": "--hwnd requires a hexadecimal window handle"
  }
}
```

- `command` is the command path with spaces, such as `doctor`, `provider presets`,
  `desktop inspect` or `extensions browser check`.
- `error.code` is one of the codes below.
- `error.message` is short and hides absolute paths and URLs. It never includes
  credentials or provider data.
- `checks` and `action` appear only for commands that produce them.

Error codes:

- `invalid_argument`: an argument is missing, repeated, malformed, conflicting or names a
  value that cannot be used. Examples are an unknown verification runner or permission
  profile, an endpoint with credentials in it, `--json` on `result`, and
  `provider credential clear` without `--yes` outside a terminal.
- `feature_unavailable`: this build does not include the feature.
- `database_unavailable`: the database is missing or cannot be opened.
- `required_check_failed`: a required check failed, as in `doctor`.
- `browser_definition_missing`: `browser-control.stdio` is not installed.
- `browser_dependencies_missing`: the browser adapter dependencies are not ready.
- `browser_prepare_failed`: installing or verifying a browser dependency failed.
- `confirmation_mismatch`: a desktop confirmation does not match its target.
- `interactive_required`: the command needs an interactive console.
- `not_found`: the run, session, change, provider profile, skill or other record does not
  exist in this project. A record that belongs to another project is reported the same
  way. `changes list`, `changes diff` and `changes restore` with `--json` print this code
  in their one machine response (`type: "command_failed"`, `code: "not_found"`).
- `command_failed`: any other failure.

A command line that cannot be parsed, such as a missing value or an unknown option, exits
with `2`. Every other failure exits with `1`, including a well-formed request that the
project rejects with `invalid_argument`, such as `goal attest` on a goal without owner
attestation.

Some commands keep their own output:

- `doctor --json` always prints its full report. On a required failure it adds a top-level
  `error` with code `required_check_failed`. The report includes the workspace and
  database paths you passed.
- `desktop <action> --json` keeps the keys `action`, `dry_run`, `applied` and `built`, and
  uses `command: "desktop.<action>"`. Its `error` is an object with `code` and `message`.
- `extensions browser check` and `extensions browser prepare` print their full readiness
  report and add an `error` object on failure. Their `next_action` and `install.commands`
  fields can include your workspace and database paths, because they are repair
  instructions.
- `extensions browser status` always prints JSON, with or without `--json`. In a build
  without extensions it prints the `feature_unavailable` error object and exits with `1`.
- `result` always prints one JSON result envelope, so `result --json` is rejected with
  `invalid_argument`. Remove `--json`.
- `desktop status` in a build without desktop control fails with `feature_unavailable`,
  like `desktop list`. This matches the `unavailable` entry in `commands --json`.
- `run --json` streams events as JSON Lines while the run works, starting with
  `command_accepted` and ending with one `command_completed` or `command_failed` line.
  `provider probe --json` and `changes --json` write one final machine response. None of
  them adds a second error object. `result` and `--final-result` print the final-result
  document. `compact` and `context` print their own JSON status objects.
- Successful output is unchanged. `schema_version` and `ok` are added to errors only.

## Pair devices and control one from another

Two devices on the same network can be paired, for example your phone and your PC.
Pairing only lets them recognize each other. It grants no permission: settings, keys and
approvals stay on each device.

1. On one device, start waiting: in the app, Settings > Devices > Wait for a device, or
   `argentum device pair --listen` in a terminal. It shows the address to connect to.
2. On the other, connect to that address: enter it under Settings > Devices and press
   Connect, or run `argentum device pair --connect 192.168.0.3:47910 --name Phone`.
3. Both devices show the same six digits. Confirm only when they match.

`device list` shows paired devices and `device forget FINGERPRINT` removes one. In the app,
paired devices are listed under Settings > Devices with a Forget button.

To control the app from a paired computer, turn on "Let paired devices control this app"
under Settings > Devices. The app shows the address it listens on, port 47911 by default.
Then, on the computer:

```powershell
& $exe device connect 192.168.0.3:47911
```

Type JSON Lines requests, one per line, in the same format as `serve`. For example:

```json
{"protocol_version":1,"request_id":"1","type":"command","command":{"kind":"submit_task","prompt":"Summarize README.md"}}
{"protocol_version":1,"request_id":"2","type":"command","command":{"kind":"list_sessions"}}
```

A paired device can send tasks, cancel a run and browse sessions. Settings, keys,
permissions and approvals are refused with `not_allowed_remotely`; they stay on the
device that does the work, and the run uses that device's own provider and policy. The
app has no screen for controlling another device yet; use `device connect` from a
computer. `argentum device serve` offers the same from a terminal session on a computer.

## Desktop commands

These are available on Windows.

```powershell
& $exe desktop status --json
& $exe desktop look --window 'Untitled - Notepad'
& $exe desktop run --window 0x1234 --steps '[{"do":"press","on":"Save"}]' --confirm 0x1234
& $exe desktop run --window 0x1234 --steps '[{"do":"click","on":"120,340"}]' --confirm 0x1234
& $exe desktop list --json
& $exe desktop inspect --hwnd 0x1234 --depth 4 --json
& $exe desktop screenshot --hwnd 0x1234 --output C:\absolute\shot.png --json
& $exe desktop invoke --hwnd 0x1234 --element 'path=0/1' --confirm 0x1234 --json
& $exe desktop type --hwnd 0x1234 --element 'path=root' --text 'hello' --confirm 0x1234 --json
& $exe desktop keys --hwnd 0x1234 --element 'path=root' --chord Ctrl+S --confirm 0x1234 --dry-run --json
```

Desktop JSON has `schema_version`, `ok`, `command` (`desktop.<action>`), `action`,
`dry_run`, `applied`, `built`, and `result` or `error`. `invoke`, `type` and `keys` need
`--confirm HWND` with the same window handle as `--hwnd`. With `--dry-run`, Argentum finds
and rechecks the window and element and prints what it would do, but sends no input and
takes no screenshot. The confirmation is still required, and the output shows
`dry_run: true` and `applied: false`. For a real action, `applied: true` only means the
call succeeded. Look at the application to see the result.

The safety rules for desktop control are in
[Windows application control](WINDOWS_APPLICATION_CONTROL.md).

## Command index

`argentum commands` lists every command with its group, summary and whether this build has
it. `argentum commands --json` prints the same list as an object with `schema_version`,
`command: "commands"`, `ok` and `commands`. Each entry has `group`, `path`, `summary`,
`availability`, `feature` and `mutation`.

- `availability` is `available`, `reserved` or `unavailable`. A command that needs a
  feature missing from the build is `unavailable`.
- `feature` is `null`, `extensions`, `desktop-control` or `artifacts`.
- `mutation` is true for commands that can change saved state or write files.

Reserved names are recognized but do nothing. They print "is not available in this version
of Argentum Genesis" and exit with `1`. The reserved names are `model`, `profile`,
`module`, `plugin`, `mcp`, `migrate`, `prompt`, `self` and `update`. Use
`provider models`, `provider save`, `harness module` and `extensions` for what the first
few suggest. Shell completion is not included.

| Command | Group | What it does | Needs |
| --- | --- | --- | --- |
| `commands` | core | List the CLI surface, availability and feature gates |  |
| `chat` | core | Open the interactive terminal shell |  |
| `setup` | core | Run deterministic first-run onboarding |  |
| `doctor` | core | Read-only workspace, database, provider, harness and recovery diagnostics |  |
| `page` | core | Read a web page as text |  |
| `serve` | core | Keep one runtime alive and exchange protocol v1 JSONL on stdin/stdout |  |
| `run` | core | Submit one task and stream its output |  |
| `result` | core | Read one settled run result without launching work |  |
| `diagnostics` | core | Read bounded metadata for one run |  |
| `accounting inspect` | core | Inspect accounting reservations read-only |  |
| `accounting resolve` | core | Resolve an accounting reservation with owner confirmation |  |
| `skills list` | core | List project-local skills |  |
| `skills inspect` | core | Inspect one project-local skill |  |
| `import` | core | List MCP servers, skills and commands from Claude Code, Codex and OpenCode, and import the ones you pick |  |
| `status` | core | Show workspace and provider readiness. Read-only while another host owns the database |  |
| `terminal-diagnostic` | core | Write one synthetic terminal diagnostic |  |
| `local-chat` | core | Open llama.cpp coding chat with policy-controlled tools |  |
| `local-text` | core | Open explicit text-only local chat |  |
| `context` | core | Preview selected working-context metadata |  |
| `instructions` | core | Preview selected project instruction metadata |  |
| `compact` | core | Summarize messages of the active session, take a summary back, or set when it happens |  |
| `workspace status` | core | Show the persisted workspace selection |  |
| `workspace set` | core | Set the persisted workspace selection, or the one kept beside a --database |  |
| `workspace list` | core | List your projects |  |
| `workspace hide` | core | Take a project off the list and keep its chats |  |
| `workspace show` | core | Put a project back on the list |  |
| `sessions` | core | List durable sessions for the current workspace. Read-only while another host owns the database |  |
| `tool list` | core | List registered developer tools and availability |  |
| `provider probe` | provider | Probe one configured provider |  |
| `provider list` | provider | List provider profiles |  |
| `provider save` | provider | Save a provider profile |  |
| `provider presets` | provider | List provider catalog presets |  |
| `provider add` | provider | Add a profile from a provider preset |  |
| `provider login` | provider | Start ChatGPT browser sign-in |  |
| `provider login-new` | provider | Start a new ChatGPT browser sign-in |  |
| `provider accounts` | provider | List ChatGPT accounts |  |
| `provider account` | provider | Select a ChatGPT account |  |
| `provider logout` | provider | Sign out of a ChatGPT account |  |
| `provider remove` | provider | Remove a provider from this project |  |
| `provider select` | provider | Select a provider profile |  |
| `provider models` | provider | List models for a provider profile, with build identity. Read-only while another host owns the database |  |
| `provider refresh` | provider | Same as provider models: ask the provider for its current model list |  |
| `provider usage` | provider | Show the limits and balance a provider profile reports, and your custom usage sources (network, read-only) |  |
| `usage source` | usage | List, add (`LABEL URL [--key-stdin]`) or remove custom usage sources (settings write; adding approves network use for that address) |  |
| `provider model` | provider | Select a model for a provider profile |  |
| `provider budget` | provider | Declare model budget limits. A maximum output above the limit the provider's model list gives is refused, and the request is not sent. |  |
| `provider context` | provider | Configure local llama.cpp context |  |
| `provider local-preset` | provider | List local hardware presets, or pick one and set local model values (KV cache, flash attention, sampler) |  |
| `provider credential set` | provider | Save a secure provider credential |  |
| `provider credential clear` | provider | Clear a secure provider credential |  |
| `session select` | session | Select the active session |  |
| `session inspect` | session | Inspect one session |  |
| `session work` | session | Show what the time and the tokens of a session went to |  |
| `session pin` | session | Pin a session |  |
| `session unpin` | session | Unpin a session |  |
| `session archive` | session | Archive a session |  |
| `session unarchive` | session | Unarchive a session |  |
| `session title` | session | Set a session title |  |
| `session fork` | session | Fork a session, or only its messages up to one run with `--through RUN_ID`. It asks to confirm in a terminal; without one, add `--json` |  |
| `session ask` | session | Ask about a session without changing it |  |
| `session recap` | session | Sum up in a few sentences where a session stands |  |
| `session undo` | session | List what the agent did beyond files, or take one action back |  |
| `session worktree` | session | Show where sessions work, and bring the changes of a worktree into the project |  |
| `session plan` | session | Choose whether a session plans before it works, with `on` or `off` |  |
| `session back` | session | Take a message and everything after it back, named by its run |  |
| `session bring-back` | session | Undo the last `session back` |  |
| `session leave-out` | session | Keep a message, and all that was done for it, from the model |  |
| `session include` | session | Let the model read that message again |  |
| `session export` | session | Write one session's messages and events as JSON, to a file with `--out` |  |
| `goal status` | goal | Show the active goal contract |  |
| `goal limits` | goal | Amend aggregate goal limits |  |
| `goal criteria` | goal | Set goal verification runners |  |
| `goal attest` | goal | Attest goal completion |  |
| `goal supervise` | goal | Supervise a finite goal |  |
| `goal deliver` | goal | Deliver a finite multi-stage goal |  |
| `goal set` | goal | Set a goal objective and budgets |  |
| `goal pause` | goal | Pause the active goal |  |
| `goal resume` | goal | Resume a paused goal |  |
| `goal clear` | goal | Clear the active goal |  |
| `harness status` | harness | Show harness composition and readiness |  |
| `harness modules` | harness | List modules with what each can reach |  |
| `harness profile` | harness | Select a harness profile |  |
| `harness surface` | harness | Show or hide a harness surface |  |
| `harness execution` | harness | Select an execution policy profile |  |
| `harness capability` | harness | Enable or disable a capability |  |
| `harness module-setting` | harness | Set an agent module setting as KEY=VALUE |  |
| `harness hook` | harness | List, add or remove owner hooks before and after tool calls and at run start and stop |  |
| `harness code-servers` | harness | List the language servers that the code checks can use on this computer |  |
| `harness backend` | harness | Enable or disable a local backend |  |
| `harness module` | harness | Install, enable, disable or remove a module |  |
| `harness trajectory` | harness | Inspect a session trajectory |  |
| `learn list` | learn | Show corrections, workflow versions and comparisons |  |
| `learn add` | learn | Keep a correction and the command that was right |  |
| `learn remove` | learn | Remove a correction |  |
| `learn propose` | learn | Add a workflow version, yours or one the model writes |  |
| `learn compare` | learn | Try a version against the one in use |  |
| `learn approve` | learn | Use a compared version |  |
| `learn rollback` | learn | Go back to the version used before |  |
| `widgets list` | widgets | Show the widgets of the project |  |
| `widgets show` | widgets | Print what a widget shows now |  |
| `widgets set` | widgets | Keep a widget from a JSON file |  |
| `widgets move` | widgets | Put a widget somewhere else |  |
| `widgets remove` | widgets | Remove a widget |  |
| `widgets allow` | widgets | Let a widget run its command or read its page |  |
| `voice listen` | voice | Speak and print the words, recognized on this computer |  |
| `voice file` | voice | Print the words of a WAV recording |  |
| `voice say` | voice | Read text aloud |  |
| `voice list` | voice | List the installed voices and the one in use |  |
| `voice set` | voice | Choose the voice, speed, pitch and reading every reply |  |
| `voice install` | voice | Download Argentum's own voice and choose it |  |
| `voice remove` | voice | Delete Argentum's own voice |  |
| `desktop status` | desktop | Show desktop-control build and capability status | `desktop-control` build |
| `desktop list` | desktop | List bounded top-level windows | `desktop-control` build |
| `desktop inspect` | desktop | Inspect a bounded UIA element tree | `desktop-control` build |
| `desktop screenshot` | desktop | Capture one bounded window PNG | `desktop-control` build |
| `desktop invoke` | desktop | Invoke one observed element | `desktop-control` build |
| `desktop type` | desktop | Type bounded text into one element | `desktop-control` build |
| `desktop keys` | desktop | Send bounded key chords | `desktop-control` build |
| `desktop look` | desktop | List usable windows, or read one window quickly | `desktop-control` build |
| `desktop run` | desktop | Carry out several steps in one application | `desktop-control` build |
| `permissions list` | permissions | Inspect permission profiles |  |
| `permissions allowed` | permissions | List what you allowed for good |  |
| `permissions select` | permissions | Select a permission profile |  |
| `permissions grants` | permissions | List approval grants |  |
| `permissions revoke` | permissions | Revoke an approval grant |  |
| `verification list` | verification | List fixed verification runners |  |
| `verification inspect` | verification | Inspect verification runner state |  |
| `verification approve` | verification | Approve one verification runner |  |
| `verification status` | verification | Show verification status |  |
| `changes page` | changes | Page durable change history |  |
| `changes list` | changes | List changes for one run |  |
| `changes diff` | changes | Show one change diff |  |
| `changes restore` | changes | Request an approved restore |  |
| `changes recovery` | changes | Retry or restore a change operation |  |
| `device show` | core | Show this device's pairing fingerprint, creating its key on first use |  |
| `device list` | core | List the devices paired with this one |  |
| `device pair` | core | Pair with another device on the local network after comparing a code |  |
| `device forget` | core | Forget a paired device |  |
| `device serve` | core | Serve this device's command protocol to one paired device |  |
| `device connect` | core | Send command protocol requests to a paired device |  |
| `local status` | local | Show whether the optional llama.cpp runtime is installed and how to install it |  |
| `local install-runtime` | local | Download and install the llama.cpp runtime after you confirm it |  |
| `local search` | local | Search Hugging Face for GGUF models |  |
| `local use` | local | List downloaded models, or select one for the workspace |  |
| `local models` | local | List local models and quantizations with this computer's fit estimate |  |
| `local download` | local | Download one model and quantization after you confirm it, with a percentage |  |
| `recovery inspect` | recovery | Inspect abandoned local owner state |  |
| `recovery reconcile` | recovery | Reconcile abandoned local owner state |  |
| `recovery review` | recovery | Review one recovery revision |  |
| `extensions inspect` | extensions | Inspect a package | `extensions` build |
| `extensions install` | extensions | Install a reviewed package | `extensions` build |
| `extensions configure` | extensions | Configure an extension definition | `extensions` build |
| `extensions browser setup` | extensions | Configure the first-party browser adapter | `extensions` build |
| `extensions browser status` | extensions | Show browser adapter definition status | `extensions` build |
| `extensions browser check` | extensions | Check browser runtime readiness | `extensions` build |
| `extensions browser prepare` | extensions | Prepare browser dependencies with explicit network consent | `extensions` build |
| `extensions list` | extensions | List installed extension records | `extensions` build |
| `extensions status` | extensions | Show extension records and readiness | `extensions` build |
| `extensions receipts` | extensions | Show extension operation receipts | `extensions` build |
| `extensions activate` | extensions | Activate an extension in the local owner console | `extensions` build |
| `extensions disable` | extensions | Disable an extension | `extensions` build |
| `extensions remove` | extensions | Remove an extension registration | `extensions` build |
| `extensions import-draft` | extensions | Save an imported MCP server as an inactive definition | `extensions` build |
| `extensions key` | extensions | Save a secure extension service key | `extensions` build |
| `extensions prepare-media` | extensions | Prepare a private extension image directory | `extensions` build |
| `market list` | market | List what is in this project and on this computer | `extensions` build |
| `market search` | market | Find modules, servers, skills and models | `extensions` build |
| `market show` | market | Show what an item is and can reach | `extensions` build |
| `market add` | market | Add an item and turn it on after a yes | `extensions` build |
| `market add-server` | market | Add your own MCP server | `extensions` build |
| `market add-skill` | market | Add a skill from a folder | `extensions` build |
| `market on` | market | Turn an item on after a yes | `extensions` build |
| `market off` | market | Turn an item off | `extensions` build |
| `market remove` | market | Remove an item with its key or files | `extensions` build |
| `market key` | market | Save or remove the key of an item | `extensions` build |
| `market tools` | market | Show or choose the tools of a server | `extensions` build |
| `artifacts tools` | artifacts | List local artifact tools | `artifacts` build |
| `artifacts inspect` | artifacts | Inspect a local artifact configuration | `artifacts` build |
| `artifacts serve` | artifacts | Serve a local artifact configuration | `artifacts` build |
| `artifacts verify` | artifacts | Verify a local artifact configuration | `artifacts` build |
| `model` | reserved | Reserved model-management alias; use provider models or provider model | Reserved |
| `profile` | reserved | Reserved profile-management alias; use provider save and provider select | Reserved |
| `module` | reserved | Reserved module-management alias; use harness module | Reserved |
| `plugin` | reserved | Reserved plugin-management alias; use market | Reserved |
| `mcp` | reserved | Reserved MCP server-management alias; use the market family | Reserved |
| `migrate` | reserved | Reserved explicit store-migration command; schema migration runs on open | Reserved |
| `prompt` | reserved | Reserved prompt-template management | Reserved |
| `self` | reserved | Reserved self-management command | Reserved |
| `update` | reserved | Reserved self-update command | Reserved |

## Voice

Speaking a message and hearing a reply are two modules, Voice input and Read replies
aloud. Both start off. They use the speech recognition and voices Windows already
has, and no audio is saved or sent. Argentum's own voice is an optional download.

```powershell
argentum harness capability module.voice-input enable
argentum voice listen
argentum voice file C:\path\to\speech.wav
argentum harness capability module.read-aloud enable
argentum voice list
argentum voice install
argentum voice set voice zira
argentum voice set speed 2
argentum voice set pitch -1
argentum voice set every-reply on
argentum voice say "The tests passed"
```

`voice set` changes how Argentum sounds, in the app and here. Part of a voice's name is
enough when only one voice has it, and `voice set voice ""` goes back to the voice
Windows is set to. Speed and pitch go from -10 to 10, and 0 is normal. With
`every-reply` on, `argentum chat` and the app read each finished reply of the open
session. In chat, Ctrl+C stops the reading. Add voices in Windows Settings > Time and
language > Speech.

`voice install` shows the size, source and checks of Warden Titan, Argentum's own
voice, and downloads its 497 MB from huggingface.co after you confirm. Then it is the
chosen voice, here and in the app. It speaks English, Russian and more on this
computer. `--yes` confirms without asking, and `voice remove` deletes it. A script can
download it, but only a person at the terminal can choose it.

`voice listen` records until you press Enter, for two minutes at most, and prints the
words. It needs a person at an interactive terminal, so a script or the agent cannot
open the microphone. To talk to a run while it works, use `/live` in chat. Linux
has no voice support yet.

## Windows voice draft companion

In the Windows CLI package, open `argentum-voice.exe`. Confirm to listen for
one phrase, up to 12 seconds. Windows recognizes it locally using an installed
desktop speech language. Review the result and choose Yes only if you want it
on the **system clipboard**. Paste into the Argentum composer, edit the draft,
and press Send yourself. Clipboard history or sync, if enabled in Windows, may
retain copied text. No audio is saved or sent by the companion. For a recording,
use `argentum-voice.exe --wave C:\path\to\speech.wav` instead. To emit the
transcript to standard output rather than the clipboard, explicitly add
`--transcript-only` to that file command. This is a separate Windows utility
for other programs. The app and `argentum voice` do not need it.
