<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Module categories and the Modules screen

Status: design proposal. No code changes. Written 2026-12-15 against
`development` at 0.1.5. It answers issue
[#105](https://github.com/AG064/argentum/issues/105) (Browse and Installed) and
gives [#104](https://github.com/AG064/argentum/issues/104) (learn from
corrections) a place to live as a module.

Read first: `docs/AGENT_MODULES.md`, `docs/UI_MODULES.md`,
`docs/LOCAL_MODEL_ADDON.md`, `docs/LOCAL_MODEL_MARKETPLACE.md`, `SECURITY.md`.
This document changes none of their rules. Where it touches them, it says so.

## 1. Problem

Today a capability and its one implementation are the same thing. Web search is
one module, and it only works with a SearXNG server the user already runs. A
person without one cannot use it. A model that is asked to search the web, with
the module off, can honestly say nothing about it, and often claims Argentum has
no such capability. The local runtime is the same: llama.cpp is hard-wired.

Goals:

1. Each capability is a **category**. Turning it on means picking one **module**
   for it, or taking the default.
2. Each module has a **card** that says what it does, who publishes it, what it
   needs, what it costs, what to watch out for, and what access it needs.
3. The model can learn what exists, cheaply, and tell the owner where to turn it
   on. A disabled module exposes no tools.
4. One **Modules** screen with Browse and Installed. Installing is separate from
   enabling. Access is shown before enabling and again when an update asks for
   more.
5. The CLI does everything the desktop does. Android degrades in stated ways.

Non-goals: new authority, a plugin runtime for arbitrary code, third-party
catalogs (later, see phases), paid tiers.

## 2. The model

### Terms

| Term | Meaning |
| --- | --- |
| Category | A capability the agent can have, such as `web-search`. Has a stable model-facing tool contract. |
| Module | One implementation of a category, such as `web-search.tavily`. |
| Default | The module a category uses when the owner turns it on without choosing. Per category, set by Argentum, shown on the card as "Recommended". |
| Active module | The one module currently chosen for a category. At most one per category. |
| Installed | The module's files are on this computer. Built-in modules are always installed. |
| Enabled | The category is on and this module is its active module. |

Three states are independent: installed, chosen, enabled. Installing never
enables. Choosing a module never enables the category. Enabling is the policy
switch and needs local owner authority, as today.

### Categories at launch

| Category id | Tool the model sees | Exclusive | Today |
| --- | --- | --- | --- |
| `web-search` | `web_search` | One active module | `web-search`, SearXNG only |
| `web-fetch` | `web_fetch` | One active module | `web-fetch`, built-in reader |
| `http-request` | `http_request` | One active module | New |
| `local-runtime` | none (a provider) | One active engine | llama.cpp add-on |
| `images` | none | One (built-in only) | `images` |
| `extensions` | per server | One (built-in only) | `mcp-and-skills` |
| `hooks` | none | One (built-in only) | `hooks` |

Categories with one module still appear, so the screen and the listing tool
treat every capability the same way. Later categories fit the same shape: `lsp`
(language server diagnostics), `agent-program` (ACP programs such as Claude Code
and Antigravity), `workflow-learning` (#104).

The tool contract does not change when the module changes. `web_search` takes the
same arguments and returns the same normalized result list whichever module
runs it. The model never needs to know which module is active. This is what makes
modules interchangeable. Switching module changes the approval key (the host
differs), so an approval for one module never carries to another.

### Manifest changes

The static manifest (`argentum-domain` `modules.rs`) gains fields. Existing
fields stay. A new `CategoryManifest` lists categories.

```text
CategoryManifest
  id, label, summary
  tool            model-facing tool name, if any
  exclusive       true when one module is active
  default_module  module id

ModuleManifest (existing fields kept) adds:
  category        category id
  card            ModuleCard (below)
  kind            builtin | provider-native | external-service | download | external-program
  access          Access (below)
  version         the module's own version
```

### Card fields

A card is data in the manifest, rendered the same on desktop, Android and CLI.

| Field | Content |
| --- | --- |
| `label`, `summary` | What it does, in one or two plain sentences |
| `publisher` | Who makes it: "Argentum", "Tavily", "Brave Software", "ggml-org" |
| `version`, `license` | Module version and its software license, if software is installed |
| `source` | Where it comes from: built in, a web service host, or a download address |
| `requires` | List: API key, account, card on file, install, GPU, platform |
| `cost` | Free tier, price and unit, and the date the figure was checked. Never fetched live |
| `sends` | What leaves the computer and where: "your search query goes to api.tavily.com" |
| `caveats` | Terms, privacy, rate limits, stability, known limits |
| `access` | See below. This is the part the owner approves |
| `platforms` | Windows, Linux, macOS, Android, with limits such as "HTTPS only" |
| `status` | `stable`, `experimental` or `deprecated` |
| `reviewed` | Date the card text was last checked against the vendor |

`access` is structured, not prose, so the screen can compare two versions:

```text
Access
  capabilities     Capability values the tools need (Network, ExecuteCommands, ...)
  hosts            hosts the module contacts, fixed or "set by you"
  tools            tool names exposed, with risk and whether each asks first
  secrets          names of credentials it reads from secure storage
  files            folders it reads or writes (downloads go to <data>)
  processes        programs it starts, with how each is pinned
```

An access digest (SHA-256 of the canonical form) is stored with the owner's
approval at enable time. See section 4.

### State and storage

- Category switch: the existing capability key. `module.web-search` stays the key
  for the category, so saved policies keep working (section 8).
- Chosen module: an owner setting, `module-choice` per category, in the existing
  `module_settings` table. Absent means the default.
- Module settings (address, flags) keep their kebab-case keys and per-project
  scope.
- Installed downloads: `<data>/modules/<id>/<version>/`, with a journal like the
  local add-on's, rolled back on failure.
- Access approvals: one row per module id with version, access digest and
  time. Not a grant. It records what the owner saw. Grants stay in the policy.

## 3. Security

All existing rules stand. The additions are listed so a reviewer can check each.

1. **The saved workspace policy decides.** A module declares access. It does not
   grant it. `ExecutionAuthorizer` decides each call against the persisted
   policy and owner grants, as in `docs/AGENT_MODULES.md`.
2. **Enabling and choosing need local owner authority.** Model output, tool
   arguments, remote clients, paired devices and page content cannot enable a
   category, choose a module, install, update or store a key. The listing tool is
   read-only.
3. **Install is not enable.** Installing downloads and verifies files (pinned
   size and SHA-256, publisher attestation where one exists). It starts nothing,
   grants nothing and contacts no service other than the download host.
4. **Access first.** Enable shows the card's access section. The owner confirms
   that exact digest. An update whose digest differs and is not a subset of the
   approved one is not put in and shows "Needs review" until the owner approves
   the new access. The approved version goes on until then. Something that changed
   without an update, such as a server that runs elsewhere, goes off instead. An
   update that asks for less, or the same, keeps its state. A removed host or tool
   is not a prompt.
5. **Results are untrusted.** Every module's output reaches the model marked as
   untrusted data, cut to the existing limits (48 KiB text), and cannot change
   settings, policy or approvals. Search results from any service are data.
6. **Per-host approval, still.** Every network call needs an approval bound to
   one host or one call. Run, session and workspace approvals do not open the
   network. A service module has fixed hosts (`api.search.brave.com`), and the
   approval prompt names that host. Redirects to another host need their own
   approval. Local and private addresses stay refused unless the module's local
   addresses setting is on.
7. **Keys in secure storage only.** An API key is entered in a masked field (or
   read from stdin in the CLI), goes straight to Windows Credential Manager, the
   macOS Keychain, the Linux kernel key store or the Android Keystore, and the
   field is cleared. A key is never in the policy, settings table, logs, exports,
   prompts, screenshots or argv, and is sent only to the host named on its
   card. Note the existing limit: the Linux key store is in memory and is cleared
   at restart, so Linux users re-enter keys. The card says so.
8. **No telemetry.** The catalog is embedded in the binary. Browsing contacts
   nothing. Prices and terms on cards are dated text, never fetched. A later
   remote index is fetched only when the owner presses a refresh button, as the
   speed table is. No module sends usage data, and `scripts/check-no-telemetry.py`
   keeps covering the tree. A service module sends the owner's own query to the
   service the owner chose, and the card says so before enabling.
9. **Provider-native search is different and must say so.** When the model
   provider runs the search itself (OpenAI, Anthropic, OpenRouter), the provider
   fetches pages on its servers. Argentum cannot show or approve those hosts. The
   card says this plainly: "Argentum cannot see or approve the sites this
   visits." Owner decision: provider-native search is offered for every
   provider that has it. Approval is a user setting with two values: one
   approval per search (default), or one approval for all searches of that
   module. Neither value is a host approval, because no host is known. Results
   come back inside the model's reply as untrusted text. The enable review
   shows the warning, and the setting is changed only with local owner
   authority.
10. **Provider and module data stay separate.** The provider key is never shared
    with a search module, even for the same company.
11. **External programs** (a downloaded engine, a future ACP agent) run only
    after a launch approval that shows the program, its hash and its arguments,
    on 127.0.0.1 only, in the same containment as other child processes.

## 4. Choosing and enabling: the flow

```text
Browse card
  1. Install   (only for modules with files to download; built-in: skip)
  2. Set up    key, address, or account, in the module's own fields
  3. Review    access section, cost, what is sent. Owner confirms the digest
  4. Enable    category on, this module active
  5. Switch    later: choose another module for the category. Review again
```

Rules:

- Turning a category on with no choice uses the category default, after showing
  its access and cost the same way. "Use the default" is one button, not a
  skipped review.
- Choosing a second module for an enabled category disables the first and puts
  the category into "Needs review" for the new one until confirmed. Nothing runs
  in between.
- Switching on a module that needs a key asks for the key right away, in the
  same flow, in a masked field (stdin in the CLI), and stores it in the system
  credential store. This applies to every keyed module. Cancel leaves the module
  off. A module whose key was later removed shows "Needs setup" and its calls
  fail with a clear message until the key is entered again.
- Disable and remove are always one click and never ask for more than a confirm.
  Remove deletes the module's files and its stored key if the owner ticks that.

## 5. What the model sees

### Rule

A disabled module exposes no tools, in the tool list or in a listing. The model
can learn that a capability exists and how to ask for it, and nothing else about
it.

### Always-on prompt section

One short block in the system prompt, built from the manifests and the policy at
run start:

```text
Optional capabilities. On: web-fetch. Off: web-search, http-request,
local-runtime, images, hooks. You cannot turn one on. If the owner needs an
off capability, tell them to open Settings > Capabilities and turn it on
(CLI: argentum harness capability NAME enable). Call argentum_modules for
details.
```

Estimate: about 75 tokens (about 300 characters at roughly 4 characters per
token). It grows by about 3 tokens per category, so about 100 tokens with eight
categories. This is the only always-on cost.

### `argentum_modules` tool

Read-only, no approval, same family as `ui_inspect`. Arguments: optional
`category`. It returns every category and every module, enabled and disabled:

```json
{"categories":[{"id":"web-search","state":"off","active":null,
 "default":"tavily","modules":[
  {"id":"tavily","kind":"service","needs":["api key"],"cost":"free tier"},
  {"id":"brave","kind":"service","needs":["api key","card"],"cost":"paid"},
  {"id":"searxng","kind":"service","needs":["your server"],"cost":"free"}]}],
 "howto":"Settings > Capabilities > Web search, or argentum harness capability web-search enable"}
```

Estimates, to be measured with real tokenizers in phase 1:

| Part | Tokens |
| --- | --- |
| Tool definition (name, description, one optional argument) | about 60, only when the tool is offered |
| Whole listing, about 9 categories and 25 modules, compact form above | about 900 to 1,200 |
| One category (`category` argument) | about 100 to 200 |

The tool definition is offered only when the listing is useful. To keep the cost
down: the listing carries one short line per module (no summaries), and the
model is told in the prompt section to ask for one category. Since the prompt
section already names every off capability, the model rarely needs the full
listing.

What it never returns: keys, key names, addresses the owner set, paths, hosts the
owner approved, conversation text. Fields are validated enums and fixed strings,
never free text. Cards stay in the app, not in the model's context.

## 6. Comparison tables

Research date: 2026-12-15. Prices change often. The card shows each figure with
its check date and sends the owner to the vendor page. Figures below come from
vendor pages where I could read them and from secondary sites otherwise. The
column "Source" marks which.

### 6.1 Web search

| Module | Publisher | Needs | Cost | Caveats | Source |
| --- | --- | --- | --- | --- | --- |
| SearXNG (own server) | SearXNG project, open source | A running instance with JSON output on | Free software. You pay for hosting | Metasearch: depends on upstream engines, which can block or rate limit it. JSON format must be enabled in its settings. Idle memory is not published by the project. Local install and measurements: 6.1.1 | [searx docs](https://docs.searxng.org/) |
| Tavily | Tavily | API key | 1,000 credits a month free, no card. Basic search is 1 credit, advanced 2. Paid from $30 a month, pay as you go $0.008 a credit | Built for agents. Query goes to Tavily. Terms not reviewed here | [Tavily credits](https://docs.tavily.com/guides/api-credits), secondary price roundups |
| Brave Search API | Brave Software | API key, card on file | $5 per 1,000 requests, with $5 free credit each month (about 1,000 requests), 50 requests per second, prepaid | Independent index. The old free tier is gone. Rights to store results or use them for AI were not stated on the pricing page and must be read in the terms before the card says anything | [Brave pricing](https://api-dashboard.search.brave.com/documentation/pricing) |
| Exa | Exa | API key | Search from $4 per 1,000 (lite) and $7 per 1,000 (auto) for 10 results, deep $12 to $15 per 1,000. Free allowance reported as 1,000 requests a month by one source and 20,000 by another | Semantic search, strong for research and code. Free allowance unconfirmed | [Exa pricing](https://exa.ai/docs/reference/pricing) |
| Jina Search (`s.jina.ai`) | Jina AI | API key. Blocked without a key | Token based, each search starts at 10,000 tokens. One secondary estimate is about $0.45 per 1,000 searches, unconfirmed | 100 requests a minute with a key. Returns page text with results, so responses are large | [Jina rate limits](https://jina.ai/en-US/api-dashboard/rate-limit/) |
| Kagi Search API | Kagi | Kagi account, prepaid credit | $12 per 1,000 queries per Kagi's API pricing page | Older help text mentioned a closed beta and $25 per 1,000. Confirm access before shipping | [Kagi API pricing](https://kagi.com/api/pricing) |
| Serper | Serper.dev | API key | 2,500 free queries on signup. Prepaid packs from about $50 for 50,000 queries (secondary) | Returns Google results through a third party. Terms of that arrangement are the vendor's. Credit expiry disputed between sources | [serper.dev](https://serper.dev/) |
| SerpApi | SerpApi | API key | Free plan 250 searches a month, then $25 a month and up (secondary) | Same Google-through-a-third-party caveat. Subscription, not prepaid | [SerpApi pricing](https://serpapi.com/pricing) |
| Provider-native search | The model provider | A provider that offers it, a model that supports it | OpenAI and Anthropic about $10 per 1,000 calls plus the tokens of retrieved content, with a higher OpenAI price reported for an older preview tool. OpenRouter's `openrouter:web_search` server tool uses the provider's native search when present and Exa otherwise | The provider fetches pages. Argentum cannot show the hosts or approve each one (section 3, rule 9). Results arrive in the reply | [OpenRouter web search](https://openrouter.ai/docs/guides/features/server-tools/web-search) |
| DuckDuckGo (unofficial) | DuckDuckGo. Argentum's module is not made or endorsed by them | Nothing | Free | **No official search API that I could find.** The module would read DuckDuckGo's HTML results page, the way community libraries do. Their Terms (dated 2025-01-07) and Acceptable Use Policy (read 2026-12-15) do not mention automated queries either way, and require following the Acceptable Use Policy, which bans interfering with or disrupting the service. Terms risk: automated use may be treated as a violation and the owner's address blocked. No rate limit is published. Blocks, anomaly pages and layout changes are commonly reported by users of such libraries (not measured by me), so expect failures. See 6.1.2 | [DDG terms](https://duckduckgo.com/terms), [acceptable use](https://duckduckgo.com/acceptable-use) |
| Bing Search API | Microsoft | | | Retired on 2025-08-11 and decommissioned. Microsoft points to Grounding with Bing Search inside Azure AI Agents, which is not a plain API. Not offered | [Microsoft notice](https://learn.microsoft.com/en-us/lifecycle/announcements/bing-search-api-retirement) |
| Google Custom Search JSON API | Google | | | Closed to new customers and scheduled to end on 2027-01-01, per several secondary sources. Not offered | [Brave's summary](https://brave.com/learn/google-api-shutdown/) |

Not yet checked and left out of phase 1: Perplexity's search API, You.com,
Firecrawl, Parallel. The module shape allows them later.

#### 6.1.1 SearXNG footprint and an optional local install

I did not run SearXNG for this document, so there is no measurement of mine.
What exists:

- The project publishes no idle figure that I found.
- A third-party slim image lists about 500 MiB idle with 5 workers on its Docker
  Hub page, and one blogger measured about 180 MB for a container with a 512 MB
  limit, then raised the limit to 1 GB after memory pressure. VPS guides advise
  1 to 2 GB for the host. Treat the range as roughly 180 to 500 MiB resident,
  plus Python, for a long-running process.
- It is a Python web application. Running it inside Argentum means shipping or
  downloading a Python runtime and the app, running a resident server process,
  and keeping it patched. That is not minimal overhead.

#### Measurement on this PC (2026-12-15)

Docker was not used: its data would go on C:, and the owner asked for a run
without it. I ran SearXNG from source in a Python 3.12.10 virtual environment
on A:, with the pip cache, temp folders and bytecode cache on A:, bound to
127.0.0.1. When done I stopped it and deleted everything (162 MB on disk, of
which the venv and source were 106 MB).

Host: Intel Core i5-10400F (6 cores, 12 threads), 31.9 GB RAM, Windows 11.
SearXNG source at commit `24d2ed5` (2026-12-12), default settings plus
`formats: [html, json]`, limiter off, one worker thread pool (Flask's built-in
server, not the production uWSGI or granian setup).

| Measurement | Default engines | Trimmed (duckduckgo, brave, mojeek) |
| --- | --- | --- |
| Cold start to first `/healthz` 200 | 5.3, 3.2, 3.2 s (3 runs) | 2.7, 3.1, 3.6 s |
| Idle memory (working set, before the first search) | 78 MB | 66 MB |
| Memory during 20 searches (min, mean, peak) | 78, 83, 84 MB | 67, 72, 73 MB |
| Mean CPU over 20 searches, one query every 3 s | about 1 percent of one core (0.8 CPU seconds in 82 s) | about 1 percent of one core |
| Latency per query, median | 0.66 s | 0.58 s |
| Latency per query, p95 | 3.02 s | 2.58 s |
| Latency per query, mean | 1.08 s | 0.77 s |
| Queries with results | 18 of 20 | 18 of 20 |

Method: 20 fixed technical queries, one every 3 seconds, as
`GET /search?q=...&format=json`, wall time per request, memory from `tasklist`
once a second, CPU from the process's total processor time. Idle memory read
twenty seconds apart showed no change.

Read these numbers with care:

- **It is not the official container.** SearXNG's source imports the POSIX
  `pwd` module, so it does not start on Windows as shipped. I added a stub
  `pwd.py` on `PYTHONPATH` to get it running, which is a workaround, not a
  supported setup. Upstream documents Linux and its container. A container
  adds its own overhead, and the Linux figures will differ. The production
  worker setup was not measured.
- **Search latency is mostly the upstream engines**, over one home connection,
  on one day. The first two queries of each default run returned nothing
  (two engines unresponsive while warming up), which sets the p95. Treat the
  18 of 20 as roughly 1 query in 10 empty on a cold start, fewer afterwards.
- Several default engines (Wikipedia, Wikidata, OpenStreetMap) refused to load
  without a `general.contact_url`, so the default set was smaller than a full
  install. Only 20 queries were run per configuration, once.
- Memory is the Python process's working set. SearXNG's own project does not
  state a figure, and this is far below the 180 to 500 MiB the third-party
  container reports above, so expect a container to cost several times this.
- It is a Python application, so a local install still needs a Python runtime
  and about 106 MB on disk, or a container.

What it means for the module: resident cost at idle is small (about 70 to 80
MB, about 1 percent of one core while searching), so "on demand and stopped
after idle" is a choice, not a necessity. Against the suggested bar in
question 1 (idle RAM under 300 MiB, median query under 2 seconds, fewer than 1
in 10 queries empty or blocked), memory and median pass, and empty results sit
at the edge on a cold start. Upstream failures remain the main risk, and the
Windows run depended on a stub.

Position:

- SearXNG is a module with two forms. **Connect** keeps today's behavior: an
  address for a server the owner already runs. **Local install** is new, off
  by default, and the owner confirmed it should exist.
- Local install does not bundle Python or Docker. It would start the official
  container through the owner's own Docker (shown as a requirement on the
  card), bound to `127.0.0.1`, started on demand and stopped after an idle time
  set by the owner, with the launch approval showing the image digest and
  arguments. A pinned non-Docker bundle is a later option, decided from the
  measurements.
- The card shows the measured idle RAM, search RAM and CPU, and cold start as
  "measured on this setup, date", once they exist. Until then it says "not
  measured" and gives no figure.
- A local server is a loopback address, so the module sets its own narrow
  exception to the local-address refusal, for its own port only.

#### 6.1.2 DuckDuckGo module

Honest summary for the card and the review screen: this uses an unofficial
route, there is no API agreement, the terms do not clearly allow it, and it may
stop working or block the owner's address. It is off the recommended list and
is never a default.

- Badge `unofficial` and status `experimental`. The enable review adds a line
  "DuckDuckGo offers no search API. This reads their web page. It may break or
  be blocked, and may go against their terms."
- Behavior: a plain HTTPS GET of the HTML results page with an honest
  `User-Agent` naming Argentum. No browser impersonation, no proxy rotation, no
  cookies, no scripts.
- Rate limit proposed by Argentum, not by DuckDuckGo: at most one query every
  three seconds and thirty an hour per project. Past that the tool returns an
  error without sending.
- If the response is a block, anomaly or CAPTCHA page, the tool returns "search
  provider blocked this request" and stops. It never tries to solve or bypass
  a CAPTCHA or other bot check, and backs off for ten minutes.
- Parsing is fragile. A page that does not parse returns an error, not a guess.
- Same per-host approval (`html.duckduckgo.com`, the endpoint to be verified
  in the spike) and the same untrusted-results rules as every module.
- Re-read the terms every release (open question 4 is decided: yes).

### 6.2 Web fetch

| Module | Publisher | Needs | Cost | Caveats |
| --- | --- | --- | --- | --- |
| Built-in reader (default) | Argentum | Nothing | Free | Runs locally. No scripts, no cookies, 2 MiB parse limit, 48 KiB returned. Pages that need JavaScript do not work. The host asks first |
| Jina Reader (`r.jina.ai`) | Jina AI | API key | Token based | The URL goes to Jina, which renders and returns text. Handles script pages. Third party sees every URL |
| Tavily Extract | Tavily | Tavily key | Credits | Same key as Tavily search. URL goes to Tavily |
| Exa contents | Exa | Exa key | $1 per 1,000 pages per content type | URL goes to Exa |

A service that offers both search and fetch is one publisher with two modules
that share one stored key.

### 6.3 Network requests

| Module | Publisher | Needs | Cost | Notes |
| --- | --- | --- | --- | --- |
| HTTP request | Argentum | Nothing | Free | The only module in the category |

Design of `http_request`:

- Methods: GET, HEAD, POST. PUT, PATCH and DELETE are left out of version 1
  because they change remote state in ways an owner cannot judge from a host
  name. Revisit with per-method approval.
- Arguments: `url`, `method`, `headers` (an allow-listed set, no `Authorization`,
  `Cookie` or `Proxy-*` from the model), `body` (text, at most 64 KiB, JSON or
  form), `timeout`.
- Approval key: `METHOD host`. A GET to `api.example.com` and a POST to it are
  separate approvals. A POST approval prompt shows the full body and headers.
- Same safety as web fetch: https only unless local addresses are allowed, no
  credentials in the URL, resolved address pinned, redirects stay on the host,
  response cut to 48 KiB, binary refused, no cookies kept.
- Owner-set header values for a host (for example an API token) are version 2.
  They would be kept in secure storage, sent only to that exact host, and never
  shown to the model. See open question 7.

### 6.4 Local model runtime

| Engine | Publisher | License | Platforms | Models | Launch | API | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| llama.cpp (default, current) | ggml-org | MIT | Windows add-on today (Vulkan x64 build), Linux and macOS builds exist | Any GGUF | `llama-server` child process, pinned build, approval shows files and hashes | OpenAI-compatible on 127.0.0.1 | Stable. See `docs/LOCAL_MODEL_ADDON.md` |
| Strata (optional) | Niko1221 on GitHub (an individual account). The README names no company | MIT per its README | Windows x64, Linux x86_64, macOS arm64 (M1 or newer, macOS 15 or later per the Atomic Chat article) | Specific supported packs: Qwen3.8-Flash-Next, Qwen4-35B-A3B, Qwen3.6-35B-A3B, Hy4-Flash, Inkling 2 Mini and others, in quantized builds that Strata publishes or links. The README links GGUF files for some packs, but does not state that arbitrary GGUF files load | `strata launch` from the terminal, or the desktop installer. `strata connect` prints settings for other tools | The README says tools connect through OpenAI- and Anthropic-compatible APIs. Its port and endpoint list are not in the pages I read | Young: first release 2026-09-24, version 0.2.32 at the time of reading. Fast moving |

Strata sources: [Atomic Chat article, 2026-11-27](https://atomic.chat/blog/guides/strata-llm-inference-engine),
[Strata repository README](https://github.com/Niko1221/Strata).

What the sources say about hardware: NVIDIA RTX 20 series and newer, AMD RX
7700 and newer (older RX 6000 experimental), Intel Arc on Linux only, Apple
silicon M1 or newer. Some packs start on a 6 GiB card or a 16 GiB Mac, and the
largest need 64 to 128 GiB of system memory beside an 8 to 16 GiB card. It is
built for large mixture-of-experts models on consumer hardware, which is a
different job from running small dense models.

What I could not confirm, and the card must not claim until a spike does:

- the server's port, endpoints and whether it implements tool calls and
  streaming the way Argentum's OpenAI route needs;
- whether it loads user-supplied GGUF files and LoRA or projector files, which
  Argentum's `.adapters` mechanism relies on;
- the named GPU backends (CUDA, Vulkan, Metal, ROCm);
- signed releases or attestations. llama.cpp has a Sigstore attestation that
  Argentum verifies offline. For Strata, assume none until checked, so the pin is
  SHA-256 only, which proves integrity and not who built it;
- third-party security review.

How Argentum would offer it, if the spike passes:

- A `local-runtime` module of kind `download` with the same install journal,
  pinned size and SHA-256, and launch approval as llama.cpp.
- Shown as "Recommended for this computer" only when the hardware read (the
  marketplace's DXGI and memory read, local only) shows a supported GPU and
  enough memory. It is never the default.
- Marked `experimental` until the spike, and the model list shows only packs it
  supports. The marketplace's GGUF search stays tied to llama.cpp.
- If the standalone server speaks the OpenAI format, Strata is one more local
  OpenAI-compatible provider endpoint, and the work is the launcher and the
  pinned download, not a new provider adapter.

## 7. The Modules screen

Replaces the Capabilities list for modules and the local-model sections of
Settings > Providers over time. Uses design system tokens (`docs/ARGENTUM_DESIGN_SYSTEM.md`):
`surface` cards on `canvas`, `r-lg` radius, `s4` padding, `accent` only for the
primary action, `ok` and `warn` for state. The approval prompt keeps `TrustTheme`
colors, and the access review uses the same fixed colors, since it is an
approval.

### 7.0 A module that is off adds nothing to the app

Owner rule: modules should not take space in the interface unless enabled. A
module that is off, or installed but not enabled, adds no tab, side panel,
button, composer item, status bar item, settings page, command palette entry,
sidebar section, badge or notification to the main interface. It exists only on
the Modules screen and in its card, and in the model's listing as text.

- The Modules screen has one entry point, and it is the only place a module is
  advertised. A count of available updates shows on the Installed tab of that
  screen only, never as a badge on the sidebar, header or status bar.
- A module's surfaces (`surfaces` in the manifest) appear only while the module
  is enabled and disappear the moment it is disabled. A module with no
  surfaces, such as every search module, never adds any interface at all. Its
  only visible sign when on is that the agent can use it, shown in the usual
  tool call rows.
- Nothing is drawn as a "locked" or "coming soon" placeholder in the main
  interface. That text stays inside the Modules screen.
- Checked against this document: sections 7.1 to 7.4 are all inside the Modules
  screen. The enable review and the update review are dialogs opened from it and
  from the approval prompt, which only appears when a run needs it. The model
  listing (section 5) is prompt text, not interface. The CLI has no resident
  interface. Section 7.6 greys out unavailable modules only in Browse. Settings
  > Capabilities, which today lists every module, stays as the policy view
  (question 10) and is not a place that modules appear.
- Consequence for local models: the local llama.cpp entry in the first-run
  provider list and in Settings > Providers (and the "Local model add-on" and
  marketplace sections) would show only when the `local-runtime` module is
  enabled. A new user who wants local models is sent to the Modules screen.
  This changes first run today, so it needs the owner's decision (question 13).
- Each module adds no memory or CPU while off: no process, no timer, no
  background check, and no code path run at start, apart from reading its
  manifest.

### 7.1 Browse

```text
+--------------------------------------------------------------------------+
| Modules                                          [ Search modules...   ] |
| [ Browse ]  Installed (3)                                                |
+--------------------------------------------------------------------------+
| All  Web search  Web fetch  Network  Local models  Extensions  More...   |
+--------------------------------------------------------------------------+
| WEB SEARCH   Pick one                                                    |
| +---------------------------+ +---------------------------+ +----------  |
| | Tavily       Recommended  | | Brave Search API          | | SearXNG    |
| | Tavily         v1.0       | | Brave Software            | | Your own.. |
| | Search built for agents.  | | Independent web index.    | | Metasearch |
| | Needs: API key            | | Needs: API key, card      | | Needs: ser |
| | Cost: 1,000 free / month  | | Cost: $5 per 1,000        | | Cost: free |
| | [ Details ]               | | [ Details ]               | | [ Details  |
| +---------------------------+ +---------------------------+ +----------  |
| WEB FETCH ...                                                            |
+--------------------------------------------------------------------------+
```

Cards in a responsive grid, three across at the chat width tokens, two at
narrow desktop, one on a phone. A card shows the label, publisher, one line
of summary, "Needs" and "Cost" as short chips, a badge ("Recommended",
"Installed", "Enabled", "Needs review", "Experimental") and one button. The
button reads Details on Browse. Cards in one category show "Pick one" in the
section header, so the exclusive rule is visible.

### 7.2 Detail

```text
< Back                         Tavily                         [ Install ]
Search built for agents.          Publisher Tavily   Version 1.0   Free tier
------------------------------------------------------------------------
What it does     Sends your query to api.tavily.com, returns titles, links
                 and snippets to the agent as untrusted text.
Requires         API key from tavily.com. No card for the free tier.
Cost             1,000 credits a month free. Checked 2026-12-15. See vendor.
Sends            Your search query, to api.tavily.com. Nothing else.
Caveats          Query is handled under Tavily's terms. Linux: key is cleared
                 at restart.
Access           Network   Hosts: api.tavily.com   Tool: web_search (asks per host)
                 Secrets: tavily/api-key
Platforms        Windows  Linux  macOS  Android (HTTPS)
------------------------------------------------------------------------
```

The Access block is a table, not a paragraph, and is the same data the CLI
prints.

### 7.3 Enable review

```text
Turn on Web search with Tavily?
  This module can:  contact api.tavily.com with your queries (asks first)
  It will use:      key  tavily/api-key   (set: yes)
  Cost to you:      free tier, then billed by Tavily
                    [ Cancel ]   [ Turn on ]
```

Fixed `TrustTheme` colors, shown above everything, never hidden, text built from
the manifest and never from model text.

### 7.4 Installed

```text
Installed
+--------------------------------------------------------------------------+
| Web search   Tavily 1.0        [On ]   Access: network, 1 host  [ Change ]|
| Web fetch    Built-in reader   [Off]   Access: network                    |
| Local model  llama.cpp b12650  [Off]   Update available   [ Review update]|
+--------------------------------------------------------------------------+
```

Each row: category, module and version, a switch, a short access summary, and
actions Change (pick another module in the category), Update, Remove. An update
that asks for more access shows "Needs review" in `warn`, and the version that is
here goes on until the owner reviews the difference:

```text
Update llama.cpp b12650 to b12710
  New access:   + Reads  <data>/models-extra
  Unchanged:    Starts llama-server on 127.0.0.1 (asks first)
  Removed:      none
                [ Keep current ]   [ Approve and update ]
```

Acceptance test from #105: the owner finds a module, opens its card, reads its
access, installs it, enables it and disables it without leaving this screen.

### 7.5 Details to settle with pixel checks

Follow the owner's UI rule: check zoomed at several scales and text sizes before
merge. Specific checks: long publisher names, a card with three requirement
chips, a category with eight modules, an update diff with ten lines, the Linux
note, a very large font scale, and `reduced-motion`. `ui_snapshot` gets one
state per screen above.

### 7.6 Android

- The same screen at narrow width: one column, the detail opens as its own page,
  every control at the 48 px touch size, no hover-only information.
- Works: browse, read cards, enable and disable, choose a module, enter a key
  into the Android Keystore, service modules over HTTPS.
- Does not work, and the card says "Not available on this device": downloads
  of desktop engines (llama.cpp and Strata add-ons), local program modules
  (hooks, local MCP programs), SearXNG on `localhost`.
- A module that needs the desktop is shown, greyed, in Browse so the catalog is
  the same on every device, with the reason. It is hidden from the model's
  listing as not installable here.

## 8. The CLI

Parity is required: every action in section 7 has a command, and each prints
the same card and access data. Output has `--json`. The commands extend
`argentum harness module` and add `argentum modules` as an alias (the
top-level `module` alias is reserved today).

```powershell
argentum modules list [--category web-search] [--installed] [--json]
argentum modules show tavily
argentum modules install llama-cpp
argentum modules key tavily
argentum modules use web-search tavily
argentum modules enable web-search
argentum modules disable web-search
argentum modules update llama-cpp
argentum modules remove llama-cpp [--forget-key]
```

- `show` prints the card, including the access table and the check date.
- `key` reads the key from the terminal with echo off or from standard input. It
  never takes the key as an argument. It stores it in the system credential
  store.
- `use` chooses the module for a category. It does not enable.
- `enable` prints the access block and asks for confirmation, or takes
  `--approve-access DIGEST` where DIGEST is the digest printed by `show`, so a
  script can confirm exactly what was reviewed. Local owner authority is
  required, as for `harness capability`.
- `update` prints the access difference first and exits without changing
  anything when the access grew and no `--approve-access` was given.
- Existing commands keep working: `harness capability module.web-search enable`,
  `harness module-setting web-search search-address=...`.
- Interactive `argentum chat` gets `/modules` as a read-only list.

## 9. Migration from today

- `module.web-fetch`, `module.web-search`, `module.images`, `module.hooks` and
  `extension.external` stay as category switch keys. Saved policies, CLI scripts
  and `harness status` keep working.
- Today's `web-search` becomes module `web-search.searxng`. A project with a
  `search-address` set gets `module-choice web-search = searxng` written on the
  first start of the new version, so nothing changes for it. A project without
  one gets no choice, and the category stays off.
- A category that is off stays off. No module is enabled by migration. A project
  that had Web search on keeps it on with SearXNG.
- `web-fetch` becomes `web-fetch.builtin`, `images`, `hooks` and `mcp-and-skills`
  become single-module categories. The model-facing tool names do not change.
- The local add-on becomes module `local-runtime.llama-cpp`, with its files where
  they are. Its journal, pins and attestation check are reused. Existing
  installs show as Installed with no download.
- Settings > Capabilities keeps working during the transition and links to
  Modules. The model marketplace keeps its Settings > Providers section until
  the Modules screen carries local models.
- Tests that count tools or tables need updating, as the modules hand-over note
  lists.

## 10. Phases

Version targets are suggestions. The roadmap places the marketplace in 0.2.0.

| Phase | Content | Suggested target |
| --- | --- | --- |
| 1. Model and listing | Category and card fields in `modules.rs`, `module-choice`, migration, the prompt section and `argentum_modules` tool, `argentum modules list` and `show`. No new network modules | 0.1.6 or 0.1.7 |
| 2. Search modules | `web-search` becomes pluggable. Tavily, Brave, SearXNG (connect) and DuckDuckGo (unofficial) first, covering a free no-card tier, a paid one, a self-hosted one and an unofficial one. Key entry and the enable review. Exa, Kagi, Serper, Jina after. `http_request` | 0.2.0 |
| 3. Modules screen | Browse, Installed, access review, update review on desktop and Android. CLI install, update, remove, `--approve-access` | 0.2.0 |
| 4. Engines | llama.cpp moves into the screen. Strata spike with the unknowns in 6.4. SearXNG local install module (first measurement in 6.1.1, to be repeated in a container and on Linux), and a DuckDuckGo endpoint check | 0.2.x |
| 5. Provider-native search | Every provider that has it, with the warning and the one-or-all approval setting, provider by provider | After phase 2 |
| 6. Catalog beyond built-in | JSON index with `kind`, checksums, the skills marketplace's review screen. Official and third-party clearly separate. #104 lands as a module | After 0.2.0 |

Tests: every network module is tested against a fake server on 127.0.0.1, never
the real service. A manifest test checks that each card has all fields, each
access block matches the tools, a disabled module offers no tools, and the
listing never contains a key name or address.

## 11. Recommended defaults

| Category | Default | Why |
| --- | --- | --- |
| `web-search` | SearXNG, if it measures well (measured 2026-12-15, see 6.1.1). Tavily is the option for better results | Owner decision. SearXNG needs no account or key and sends nothing to a vendor, but its quality depends on upstream engines and it needs a server or a local install. Tavily has a free tier without a card and is built for agents. Until a local install exists, the first-run default stays unset and the card offers both |
| `web-fetch` | Built-in reader | Local, no key, no third party sees the URL |
| `http-request` | Argentum HTTP request | Only module |
| `local-runtime` | llama.cpp | Any GGUF, pinned, attested, already shipped. Strata is offered, never the default |
| Others | The single built-in module | |

"Default" means what the one-click button uses. It never turns anything on by
itself.

## 12. Open questions for the owner

1. **Search default.** Decided: SearXNG if it measures well, with Tavily as the option for better results. Still open: what counts as measuring well (suggested bar: idle RAM under 300 MiB, median query under 2 seconds, and fewer than 1 in 10 queries returning empty or blocked).
2. **SearXNG as a local install.** Decided: yes, as a module, measured first. Measured without Docker on 2026-12-15 (6.1.1). Open: the Windows run needed a stub for the POSIX `pwd` module, so is a Docker or WSL local install the supported route on Windows, or a Python bundle with a patch?
3. **Provider-native search.** Decided: all providers that have it, with a plain warning, and a user setting of one approval per search or one for all (section 3, rule 9).
4. **Reviewing prices and terms.** Decided: recheck every release, for now, and show the `reviewed` date on the card. Several vendors changed plans in 2026 (Brave removed its free tier, Bing ended, Google Custom Search ends 2027-01-01).
5. **DuckDuckGo.** Decided: add it as a module, marked unofficial and experimental, described honestly (6.1.2).
6. **Enable without a key.** Decided: switching on a keyed module asks for the key at once and stores it in secure storage (section 4).
7. **HTTP request headers.** Version 1 allows no secret headers. Add owner-set,
   per-host credential headers in version 2, or never?
8. **Strata.** Run the spike now, or after 0.2.0? Is an individual-run project
   with SHA-256 only pinning acceptable as an optional download, behind an
   "experimental" badge?
9. **Third-party catalogs.** Any plan to allow them, and with what review, since
   a module can ask for network and process access?
10. **Consolidating screens.** Should Settings > Capabilities disappear once the
    Modules screen exists, or stay as the policy view? Suggest it stays as the
    policy view.
11. **UI modules.** The interface modules (`sessions`, `usage`, and so on) are
    separate from agent modules. Should they appear on the Modules screen under
    their own category, or stay in their current Settings page?
12. **Token budget.** Is about 100 tokens always-on acceptable, or should the
    prompt section exist only when at least one category is off?
13. **Local models and first run.** Under the off-means-absent rule, local llama.cpp leaves the first-run provider list until the local-runtime module is on. Accept that, or keep a single "Local model" line in the provider list that opens the Modules screen?

## 13. Sources

All read on 2026-12-15 unless stated.

- Tavily: https://docs.tavily.com/guides/api-credits
- Brave Search API pricing: https://api-dashboard.search.brave.com/documentation/pricing
- Exa pricing: https://exa.ai/docs/reference/pricing
- Jina rate limits: https://jina.ai/en-US/api-dashboard/rate-limit/
- Kagi API pricing: https://kagi.com/api/pricing
- Serper: https://serper.dev/ ; SerpApi: https://serpapi.com/pricing
- OpenRouter web search: https://openrouter.ai/docs/guides/features/server-tools/web-search
- DuckDuckGo terms and acceptable use: https://duckduckgo.com/terms , https://duckduckgo.com/acceptable-use
- Bing Search APIs retirement: https://learn.microsoft.com/en-us/lifecycle/announcements/bing-search-api-retirement
- Google Custom Search shutdown, secondary: https://brave.com/learn/google-api-shutdown/ (a competitor with an interest in the topic)
- SearXNG memory: third-party Docker Hub page for `ronxldwilson/searxng-slim`, a blog measurement, and VPS guides. No project figure found. Not measured by me.
- SearXNG container image (not used for the measurement): https://hub.docker.com/r/searxng/searxng
- Strata: https://atomic.chat/blog/guides/strata-llm-inference-engine (2026-11-27), https://github.com/Niko1221/Strata
- MiniMax plugin screen reference, from #105: https://github.com/MiniMax-AI/mcode-stack
