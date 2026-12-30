<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Agent modules

Agent modules add capabilities that the agent itself uses, such as reading a web
page. They are different from interface modules (`docs/UI_MODULES.md`), which only
change what is shown. Every agent module is off by default, has its own switch, and
shows its permissions before it is turned on.

## One mechanism for every module

A module is a static manifest in `argentum-domain` (`modules.rs`) and an
implementation in the `argentum-modules` crate. The manifest declares:

| Field | Meaning |
| --- | --- |
| `id` | Stable module id, such as `web-fetch` |
| `capability_id` | The policy key that is the module's switch, such as `module.web-fetch` |
| `label`, `summary` | What Settings shows before the module is turned on |
| `access` | What it reaches in plain words, when that is more than its permissions say |
| `permissions` | The `Capability` values its tools need, such as `Network` |
| `tools` | Each tool's model-facing name, title, risk and whether it asks first |
| `settings` | Owner settings, each with a key, label and kind |
| `surfaces` | Interface pieces it fills, as `SurfaceId` values, if any |

The harness turns every manifest into a configurable capability that starts
disabled. Settings > Modules lists it with its summary and permissions, and
`argentum harness capability <capability_id> enable` turns it on from the CLI.
`argentum harness modules [SEARCH]` lists the same cards there.

All module tools share one tool input, `ToolInput::Module { tool, arguments }`.
The implementation of each tool provides four things:

1. a JSON schema for the model;
2. a parser that checks the arguments and returns them in a normal form, or
   refuses them before any prompt;
3. an approval key, such as `host example.com`, which is what an approval
   covers;
4. the work itself, which runs only after the runtime has authorized the call.

The runtime does not know module tools by name. It asks the module registry to
parse a call, to describe it for the approval prompt, and to run it. Adding a
module adds a manifest and an implementation, not new branches in the runtime.

## Turning a module on and off

- The switch is the module's capability in the persisted workspace policy.
  Turning it on is a policy elevation, so it needs local owner authority, the
  same as any other capability. Model output, tool arguments, remote clients,
  paired devices and page content cannot turn it on.
- A run reads the policy when it builds its tool list. A module that is off
  offers no tools, and a call to one of its tools is refused as a disabled
  capability, even if the model names it.
- Turning a module off takes effect at the next tool list and the next call. A
  run that is waiting on an approval keeps the policy unchanged until the approval
  is answered, as for every other capability.

## Authority stays with the policy

- A module never adds a grant. It only declares which capabilities its tools
  need, and the existing `ExecutionAuthorizer` decides each call against the
  saved policy and the owner's grants.
- The approval key is computed by the module from parsed arguments, never from
  free model text. The approval prompt shows the full request beside it.
- Network is never allowed by the profile alone. Every network call needs an
  owner grant, and only grants bound to one action (one host) or one tool call
  count. A grant for a whole run, session or workspace does not open the network.
- What a module returns is untrusted data. It reaches the model marked as such
  and cannot change permissions, settings or the policy.
- Module settings are owner settings, stored per project. Changing one needs
  local owner authority. A setting such as a search address chooses where a
  request goes, and the request still needs its own approval for that host.

## Modules and their state

| Order | Module | State |
| --- | --- | --- |
| 1 | `web-fetch`, `web-search`, `web-request` | Built |
| 2 | `images` | Built. See below |
| 3 | `mcp-and-skills` | Built. The existing extension host is in the standard build, and its switch is the existing `extension.external` capability (`existing_capability: true` in the manifest). `argentum extensions import-draft` turns an imported server into a reviewed definition |
| 4 | Skills marketplace | Built. See below |
| 5 | `helpers` | Built. See below |
| 6 | Hooks | Built. Owner-written commands before or after a tool, at run start and at run stop. See Hooks below |
| 7 | Worktree per session | Built, as a choice for each chat and not as a module. See [Chats in a worktree](CLI_GUIDE.md#sessions-in-a-worktree) |
| 8 | `code-checks` | Built. See Code checks below |
| 9 | Scheduled tasks, approval reviewer, run timeline, fork and replay | Planned for a later release. The reviewer only suggests and never grants |

## Code checks

`code-checks` (`module.code-checks`) gives the agent one tool, `inspect_code`. With paths
alone it answers with the errors and warnings in these files and in the rest of the project.
With one path and a symbol in it, it answers with its type, where it is defined and where it
is used. The answers come from the language server of the project's language:

| Language | Server | Where it is looked for |
| --- | --- | --- |
| Rust | rust-analyzer | The active Rust toolchains, then the Rust extension of VS Code |
| TypeScript and JavaScript | TypeScript 7, or typescript-language-server | Global npm packages |
| Python | Pyright | `PATH`, then global npm packages |
| Go | gopls | `PATH` |
| C and C++ | clangd | `PATH`, then `Program Files` |

What holds for it:

- Argentum brings no language server and downloads none. Its page in the Marketplace links
  to the maker of each one that is missing. It never looks for one inside the project.
- A language server is a program with the access of your account, and it can start others:
  rust-analyzer builds the project and runs its build scripts and macros. So each server
  asks before it starts, unless your permissions let programs run without a question.
  "Always allow" covers this server in this project and nothing else.
- What a server says is untrusted data. Argentum opens nothing that it names, and refuses
  every change that it asks for.
- At most three run at the same time. One ends after 15 minutes without a question, when you
  turn the module off or take its approval back, when the permissions become read-only, when
  its worktree is removed, and with Argentum.
- It runs in the folder that the chat works in, with a limit on its processes and memory.
- Only Windows can hold it to these limits so far. On other systems the module is not
  offered, and the tool says why.

`argentum harness code-servers` and `/code` in `argentum chat` list what is on this computer.

## Tools that need the runtime

Web fetch needs only the network. Helpers need the runtime itself: a model
request and the tools of the run. So `helpers` (`module.helpers`) is a manifest
with settings and no tools of its own, and the runtime offers the tool `helper`
while the module is on. Scheduled tasks and the reviewer need the runtime too.

What holds for a helper:

- It belongs to the run that started it. It uses the saved policy, and every call
  goes through the check that the calls of the run go through. So it can never do
  more than the run, and each approval goes to the owner, one at a time.
- Without `work` it only reads: a call that would change something is refused
  before any approval. With `work` it is one of the calls that run alone.
- It gets the brief and no part of the conversation. The brief comes from the
  model and grants nothing. The agent gets the answer, a state and a list of what
  was read, marked as unverified.
- Its calls are stored with the call that started it (`ToolTrace.within`), and its
  requests count as usage of the session. Its reasoning is not kept.
- Limits: 8 helpers a run, 4 at once, 16 requests and 40 calls when it reads, 32
  and 80 when it works, 400,000 tokens, 16 KiB for a brief and for an answer. A
  helper gets no helpers.
- With a model of its own (`model`, as `provider/model`), that provider reads the
  brief and what the helper reads. Settings say so beside the choice. If the
  provider is gone, or a goal runs, the helper uses the model of the chat.

## MCP servers and skills: configuration

The MCP module builds on the import format of the import change
(`argentum_domain::imports::ImportedMcpServer`, stored per project in
`imported_mcp_servers`): name, origin, `stdio { command, args }` or
`http { url }` transport, and the names of environment variables and headers,
never their values. Imported servers are drafts with `enabled: false`. Turning
one on is the MCP module's own owner action, which pins the executable or the
endpoint as the `extensions` build does today. Values for environment variables
and headers go to the system credential store. Skills live in
`.agents/skills/<name>/SKILL.md` with the frontmatter fields `name`,
`description`, `license`, `compatibility` and `metadata`. `allowed-tools` is not
accepted: a skill cannot widen what a tool may do.

## Skills marketplace

- The catalog is part of the program (`crates/argentum-view/src/market/catalog.rs`), so
  browsing contacts nobody. There is no account, no sign-in, no background check and no
  telemetry.
- The project's own skills are in `skills/` and come with the program. Turning one on
  writes it into `.agents/skills/` without a download.
- A skill that others publish is listed with its repository, one commit, its license, the
  SHA-256 of every file and what it can reach. Its files are downloaded when the owner
  gets it. A file that does not match is discarded, and nothing is written.
- An update never replaces a skill that somebody changed in the project, and leaves all of
  its files in place. Files that are gone can be written again; the skill is off until the
  owner turns it on.
- Installing grants nothing. An installed skill runs through the skills module,
  and every tool it uses asks as any tool does.

## Voice input and Read replies aloud

`voice-input` (`module.voice-input`) puts a Speak button in the composer.
`read-aloud` (`module.read-aloud`) puts a button on each reply. Both start off, add no
tool for the agent, and run on Windows and Android for now, with the speech engine
the system already has. On Windows, replies can also be read by Warden Titan,
Argentum's own voice.

- With Speak, the microphone is open only until you press Stop, for two minutes at
  most, and the words are added to the message box. Speak never sends them.
- With Live, each phrase is sent as you finish it: as a new message, or as a note to
  the run at work, so you can talk to Argentum while it uses your computer. Live is on
  only after you press it, and it ends when you press it again or after five minutes
  without a word. Phrases the engine is unsure of are dropped. Saying only "stop" ends
  the run. While a reply is read aloud the microphone is closed.
- The button says that it is listening for the whole time the microphone is open.
- Spoken words are never an answer to an approval and change no setting. A run started
  by voice has the same limits and asks the same approvals as a typed one.
- Audio stays on this device. It is not saved, logged or sent.
- The owner chooses which installed voice reads, its speed and pitch, and whether every
  finished reply of the open session is read. The choices are in Settings > Modules on
  the Read replies aloud card, and in `argentum voice set`. Changing one needs the
  owner, like any module setting.
- Warden Titan is a 497 MB download from huggingface.co that starts only when you
  press Download and install, or confirm `argentum voice install`. Every file is
  pinned by size and SHA-256, and a download that stops or does not match is deleted.
  It speaks on this computer, on the graphics card if it can and on the processor if
  not. The model takes about 0.5 GB of memory while it is loaded, and is let go after
  five minutes of silence. If it cannot start, the Windows voice reads instead.
- The agent cannot start either one. Turning a module off stops it at once.
- On Android, voice input needs Android 12 or later and an offline speech language.
  A phone that could only recognize speech by sending it away says so and does not
  listen. Reading aloud works from Android 9, with voices that work offline. Android
  gives the microphone only to the application in front, so Live ends when you leave
  Argentum.
- Windows desktop recognition is less accurate than a current cloud service. Check
  the words before you send them. No cloud service is offered yet.

## Widgets

`widgets` (`module.widgets`) gives the agent one tool, `widgets`, that lists, shows,
writes and removes small cards in the window. What they are and how to use them is in
`docs/UI_MODULES.md#widgets`.

- A widget is data: parts, templates and at most one source. It holds no code, no colors
  and no permission. Text in it loses control characters and marks that turn the
  direction of writing.
- Writing and removing a widget asks in the modes that ask. A write says where the
  widget stands and which file, command or page it reads.
- A source is read under the rules of `read_text`, `execute_argv` and `web_fetch`.
  Commands and pages are read only with an "always allow" for exactly that command or
  host, or in a mode that never asks. An approval for a run or a session does not count.
- Only the owner at this computer can give that yes. It is bound to the widget and to the
  command or address that was shown, so a widget that was changed in between is refused.
  The agent, paired devices and JSONL clients cannot send it.
- `show` gives the agent the values of a file or a command it could read itself. It does
  not return the text of a page or the titles of chats.
- With the module off, no widget is shown or read, and the tool is not offered. Widgets
  are kept.

## Learn from corrections

`learn-corrections` (`module.learn-corrections`) turns a correction into a test case
and tries new working instructions against it before you use them. It starts off, and
covers one thing for now: finding the right check to run before a pull request. It is
in Settings > Workspace, next to project memory, and in `argentum learn`.

1. **Keep a correction** with the command that was right. Argentum copies the
   project's CI, build and readme files next to it, so the case can be tried later and
   from another project. A file or a correction that looks like it holds a secret is
   left out.
2. **Add instructions**, in your own words or proposed by the model from this
   project's corrections.
3. **Compare** them with the ones in use. The same model plays every case twice, with
   the same limits. It sees the file names, asks for the ones it wants to read, and
   names the commands. No tool runs. Three example projects are always included, so a
   version is also tried on projects it was not written from.
4. **Decide.** You see which cases improved or got worse, and the requests and tokens
   each side took. A version that got worse at something needs a second confirmation.
   **Go back** returns to the version before.

Only the owner at this computer can put a version into use. A version is text added to
the agent's instructions. It cannot change a tool, a permission or an approval. With
the module off, the built-in workflow is used and your cases are kept. Everything is
stored on this computer. When you compare, every case goes to the selected model
provider, including the file copies from your other projects. A proposal sends only this
project's corrections. Both count toward the provider's monthly limit.

A comparison is a small sample, and models vary between runs. One case that changed is
a hint, not proof.

## Images in messages

The `images` module (`module.images`) lets the owner attach PNG or JPEG pictures
to a message, from the composer's Attach button on Windows or with
`argentum run --image FILE`. It adds no tool and needs no permission beyond the
model provider already chosen. The module is off by default. While it is off, the
Attach button still shows and explains that Images in messages must be turned on
in Settings > Modules.

- At most four pictures per message, each at most 5 MiB and 8192 pixels a side.
  The format and size are checked from the file header before anything is sent.
- What a model takes in is shown with small icons wherever models are listed.
  It comes from the provider's own model list, from the provider's published
  documentation where the list does not say it, or, for a local model, from
  whether its picture part (projector) is there. Where none of them says it, the
  icons end with a question mark. Argentum does not guess from a model's name.
- A picture is refused with the reason, and nothing is sent, when the selected
  model is known not to read pictures. When it is not known, the message box says
  so and the picture is sent. If the provider then refuses the request, the chat
  says that it was the picture.
- A model id in the module's `image-models` setting always counts as one that
  reads pictures.
- Pictures go with every request of that one run and are then dropped. They are
  never written to the session database or the event log when attached with
  `--image`. Pictures attached as files (the composer's Attach button, `--file`)
  are kept with the message; see [Attaching files](FILE_ATTACHMENTS.md).
- The OpenAI-compatible, Anthropic and ChatGPT routes send them in their own
  formats. A local llama.cpp model gets them when it was started with its
  projector, a second file that belongs to the model. The Marketplace and
  `argentum local download` fetch it with the model, by checksum, unless you turn
  "Read pictures" off or pass `--text-only`. The engine inside the Android app
  takes text only.

```powershell
argentum harness capability module.images enable
argentum harness module-setting images image-models=gpt-4o,claude-sonnet-4-5
argentum run --prompt "What is wrong in this screenshot?" --image error.png
```

## Hooks

Hooks are commands the owner writes. They run before a tool call, after a tool
call, when a run starts and when a run stops. The switch is `module.hooks`, off
by default. Turning it on needs local owner authority, as for any module.

- A hook is stored only in the local database, per project. It is never read
  from the repository, prompt text, model output, tool arguments, remote or
  JSONL clients, or paired devices. Adding or removing one needs local owner
  authority, and the authority covers that exact change. The model has no tool
  to add or see hooks.
- A hook is a program, its arguments, a point, an optional tool name (such as
  `edit_text` or `execute_shell`, the name the model calls it by), and a timeout
  from 1 ms to 5 minutes (30 seconds by default). At most 16 hooks per project. A
  tool that does not exist is refused.
- Adding a hook is the owner's yes to exactly its program and arguments, so a
  permission mode that asks about commands does not ask again when it runs. Each
  run records an approval for that one call, and nothing is allowed for longer.
  Files that the program reads are not covered: a hook that runs a script of the
  project runs whatever the script holds then.
- Everything else is the same as for a command: the same process limits apply and
  the execution is audited. Its environment holds `ARGENTUM_HOOK_POINT`,
  `ARGENTUM_HOOK_ID` and, for a tool hook, `ARGENTUM_TOOL`. Nothing from the
  model is passed to it.
- In a permission mode without commands, such as Observe, no hook runs. One that
  cannot run counts as failed, so a check that was not made never passes.
- Hooks at one point run in the order they were added. A before-tool hook runs
  before the policy check of its tool, so it can run for a call the policy then
  refuses.
- A before-tool hook that does not exit with status 0 (a nonzero exit, a
  timeout, or a program that cannot start) stops that tool call and the later
  hooks at that point. The tool does not run. The model reads that the owner's
  hook refused the call, and the hook's output as untrusted data.
- A run-start hook that fails stops the run before the model is called.
- An after-tool hook runs after the tool, whatever its outcome. It cannot stop
  anything. Its output is added to the tool result as untrusted text, cut to
  16 KiB.
- A run-stop hook cannot change how the run ended.
- Tool hooks run for every tool call the runtime executes, including the calls
  of helpers. Run-start and run-stop hooks run for each
  run that starts through the normal task path.

In the window they are under Settings > Agent > Hooks, in the order they run. The CLI
does the same:

```powershell
argentum harness capability module.hooks enable
argentum harness hook add lint --point before-tool --tool execute_shell --timeout-ms 10000 -- cargo-lint --quiet
argentum harness hook list
argentum harness hook remove lint
```

## Web fetch and web search

`web_fetch` reads one http or https page as text, using the same reader as the
Page reader. `web_search` sends a query to a search address that the owner
sets, which must answer in the SearXNG JSON format (`?q=...&format=json`).

- Each request needs an approval for its host, unless the owner chose Full Access,
  Developer or a Custom set that does not ask. An "always allow" answer covers
  only that tool and that host. Run, session, workspace and profile approvals do
  not cover network access, in any profile.
- Redirects are followed only within the approved host. A redirect to another
  host is returned to the agent as the new address, which needs its own approval.
- Addresses with credentials, non-http schemes, and hosts that are or resolve to
  loopback, private, link-local or other non-public addresses are refused, unless
  the owner turns on the module's local addresses setting. The resolved address
  is pinned for the request.
- The Observe profile has no network. Choosing a permission profile sets every
  module switch to that profile's value, which is off, as for other optional
  capabilities.
- No cookies are kept and no script runs. A page is cut at 2 MiB before parsing
  and the text returned to the model is cut at 48 KiB.
- Tests use fake servers on 127.0.0.1. No test reaches the network.

From the CLI:

```powershell
argentum harness capability module.web-fetch enable
argentum harness capability module.web-search enable
argentum harness module-setting web-search search-address=https://search.example/search
argentum harness module-setting web-fetch allow-local-addresses=true
```

Both commands need local owner authority. An empty value removes a setting.

## Web request

`web_request` sends one http or https request the agent builds: a method (GET,
HEAD, POST, PUT, PATCH or DELETE), a URL, up to 20 headers, an optional body and
a timeout. It is a separate module with its own switch and its own
`allow-local-addresses` setting. It is not read-only, because a request can send
data, so its tool is listed with the `mutation` risk.

What is checked before any approval prompt:

- The method must be one of the six above. CONNECT and TRACE are refused.
- A body is allowed only for POST, PUT, PATCH and DELETE, and is capped at 64 KiB.
- Header names must be valid. Argentum refuses `Authorization`, `Cookie`,
  `Set-Cookie`, `Host`, `Proxy-*`, `Connection`, `Keep-Alive`, `Content-Length`,
  `Transfer-Encoding`, `TE`, `Trailer`, `Upgrade` and `Expect`. Headers are
  capped at 20 and 4 KiB in total, and each value at 1 KiB.
- The timeout is 1 to 60 seconds, 20 by default. It covers the whole request,
  including the body read.
- Addresses follow the web fetch rules: http or https only, no credentials, and
  no loopback, private, link-local or other non-public address unless the owner
  sets `allow-local-addresses`.

What happens when it runs:

- The approval target is the method and the host, such as
  `web request POST api.example.com`. Reading a host does not approve writing to
  it. The approval prompt shows the method, the address, the header names and the
  body size with the first 200 characters of the body.
- Argentum adds no credentials and no cookies, and reads no key or credential
  store for a request. Any secret in a request is one the model put there, so the
  owner should read the request in the approval prompt before approving it.
- Each hop is checked again, including the addresses its host resolves to. A
  redirect to another host is never followed; it is returned as the new address
  and needs its own approval.
- Only GET and HEAD follow same-host redirects, up to 5. A redirected POST, PUT,
  PATCH or DELETE is returned to the agent as the redirect, unfollowed.
- Responses are untrusted data. The model sees the status, the content type, the
  `Location` header, the body size and the text body, cut at 256 KiB. A body that
  is not text, such as an image, is not returned.
- The result summary names the method, the final address and the status.

From the CLI:

```powershell
argentum harness capability module.web-request enable
argentum harness module-setting web-request allow-local-addresses=true
```

Tests use fake servers on 127.0.0.1 and check the policy rules above, the request
encoding, the size cap, the timeout, redirects to another host, writes that are
not redirected, and the approval target. No test reaches the network.

### Search backends

The web search module supports one backend in this release: a SearXNG-compatible
server at the address the owner sets. Search services that need an API key are
not supported yet. Supporting them needs the key to reach the search tool without
being given to the model, and that needs its own review.
