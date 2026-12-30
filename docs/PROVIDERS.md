# Providers

Argentum ships with presets for the providers below. Pick one in Settings > Providers,
or with `argentum provider add PRESET` in the terminal. Every preset can be changed:
the address, the model, and the context size are yours to set.

API keys are stored in the system credential store (Windows Credential Manager or
Android Keystore). Each key is only sent to the address of its own provider. In the
terminal you can also give a key through the environment variable listed for it.

DeepSeek, OpenCode Go and OpenRouter are tested with Argentum. The others are listed under Testing
in Settings until they have been run against Argentum. Default models were checked in
November 2026; providers change their model lists often.

## Context sizes

A model's context size, and the budget a request is checked against, come from these
sources, in order:

1. Your own setting, if you have one: Settings > Providers > **Budget and context**, or
   `argentum provider budget PROFILE_ID --limits ...` in the terminal. A size you set by
   hand always wins.
2. A built-in table, for known models such as DeepSeek and MiniMax M2.
3. The provider's own model list, when it reports a size. The fields read are in
   `crates/argentum-providers/src/lib.rs` (`ModelDescriptor::listed_context_window`):
   OpenCode Go and Zen (`limit.context`), OpenRouter, SambaNova, Featherless, Venice,
   Chutes, Avian, Requesty, Vercel AI Gateway, Novita, DeepInfra and Hugging Face.
   Sizes outside 1,024 to 16,777,216 tokens are ignored.

If none of these gives a size, Argentum asks you to set one. The default budget made from a
listed size uses up to 32,768 output tokens and a margin of 2,048 tokens, lowered for a
small window.

## Output limits

The maximum output is a limit you set in the budget. Two things check it:

- **The provider's list.** OpenCode Go and Zen list `limit.output` for each model. When
  a list gives it, a maximum output above it is refused before anything is sent, with
  `output_limit_above_model_maximum`. The provider would have answered HTTP 400. A model
  whose list gives no output limit is not checked. Budgets saved before this check are
  refused the same way on their next request.
- **The default.** The default output is 32,768 tokens. When a model's list allows more,
  the default is that limit, up to 65,536 tokens, so a reasoning model has room to
  answer after it reasons. Reasoning tokens count against the output limit.

When reasoning uses up the whole output limit and no visible text is left, the stop
reason says `reasoning used the whole output limit` and suggests raising the output
limit. When visible text was cut short, the reason stays the plain output-limit reason.

## Request bounds

Besides the token budget, a request has bounds on its size, which protect the local store
and the request body. They follow the model's window: 4 bytes of history for each token,
at least 512 KiB and at most 4 MiB, half as much again for the whole request, and 512
to 4,096 messages. Larger bodies have not been measured with a live provider.

A request is compacted before it reaches a bound, and before that when it fills the
percentage of the window the owner chose, 80 by default (`argentum compact --at`). A run
whose own tool results grow past a little under half the window shortens the oldest of
them and goes on. When nothing more can be shortened or summarized, the run stops with
`context_capacity_exceeded`, and the reason names the bound. `argentum context --json`
shows each bound and which one is closest, in `limits` and `closest_limit`.

## Hosted services

| Provider | Preset | Default address | Default model | Key variable | Notes |
| --- | --- | --- | --- | --- | --- |
| [MiniMax](https://platform.minimax.io/docs) | `minimax` | `https://api.minimax.io/v1/` | `MiniMax-M2.7` | `MINIMAX_API_KEY` |  |
| [OpenAI API](https://platform.openai.com/docs) | `openai` | `https://api.openai.com/v1/` | `gpt-5.6` | `OPENAI_API_KEY` |  |
| [DeepSeek](https://api-docs.deepseek.com) | `deepseek` | `https://api.deepseek.com/` | `deepseek-flash` | `DEEPSEEK_API_KEY` |  |
| [ChatGPT plan](https://chatgpt.com) | `chatgpt` | `https://api.openai.com/v1/` | `gpt-6-luna` | None | Uses browser sign-in instead of an API key. |
| [Anthropic](https://docs.claude.com/en/api/messages) | `anthropic` | `https://api.anthropic.com/v1/` | `claude-sonnet-5-5` | `ANTHROPIC_API_KEY` | Uses the native Messages API. |
| [Google Gemini](https://ai.google.dev/gemini-api/docs/openai) | `google-gemini` | `https://generativelanguage.googleapis.com/v1beta/openai/` | `gemini-4-argon` | `GEMINI_API_KEY` | Uses the Gemini OpenAI-compatible endpoint. |
| [Groq](https://console.groq.com/docs) | `groq` | `https://api.groq.com/openai/v1/` | `openai/gpt-oss-120b` | `GROQ_API_KEY` |  |
| [Mistral](https://docs.mistral.ai) | `mistral` | `https://api.mistral.ai/v1/` | `devstral-latest` | `MISTRAL_API_KEY` |  |
| [xAI](https://docs.x.ai) | `xai` | `https://api.x.ai/v1/` | `grok-4.6` | `XAI_API_KEY` |  |
| [Cerebras](https://inference-docs.cerebras.ai) | `cerebras` | `https://api.cerebras.ai/v1/` | `gpt-oss-120b` | `CEREBRAS_API_KEY` |  |
| [Perplexity](https://docs.perplexity.ai) | `perplexity` | `https://api.perplexity.ai/` | `sonar-pro` | `PERPLEXITY_API_KEY` |  |
| [Cohere](https://docs.cohere.com/docs/compatibility-api) | `cohere` | `https://api.cohere.com/compatibility/v1/` | `command-a-plus-05-2026` | `COHERE_API_KEY` | Uses the Cohere compatibility API. |
| [Moonshot AI](https://platform.moonshot.ai/docs) | `moonshot` | `https://api.moonshot.ai/v1/` | `kimi-k3` | `MOONSHOT_API_KEY` |  |
| [Z.AI (GLM)](https://docs.z.ai) | `zai` | `https://api.z.ai/api/paas/v4/` | `glm-5.3` | `ZAI_API_KEY` | International endpoint; mainland accounts use open.bigmodel.cn. |
| [Qwen (DashScope)](https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope) | `qwen` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1/` | `qwen3.8-max` | `DASHSCOPE_API_KEY` | International DashScope endpoint; mainland accounts use dashscope.aliyuncs.com. |
| [SambaNova](https://docs.sambanova.ai/) | `sambanova` | `https://api.sambanova.ai/v1/` | `gpt-oss-120b` | `SAMBANOVA_API_KEY` |  |
| [NVIDIA NIM](https://docs.api.nvidia.com/) | `nvidia` | `https://integrate.api.nvidia.com/v1/` | `deepseek-ai/deepseek-v4.1-flash` | `NVIDIA_API_KEY` |  |
| [Azure OpenAI](https://learn.microsoft.com/azure/ai-foundry/openai/api-version-lifecycle) | `azure-openai` | You give it | `gpt-5.6` | `AZURE_OPENAI_API_KEY` | Give your resource endpoint, such as https://NAME.openai.azure.com/openai/v1/. The model is your deployment name. |

## Aggregators and routers

| Provider | Preset | Default address | Default model | Key variable | Notes |
| --- | --- | --- | --- | --- | --- |
| [OpenRouter](https://openrouter.ai/docs) | `openrouter` | `https://openrouter.ai/api/v1/` | `openai/gpt-5.6` | `OPENROUTER_API_KEY` | Model IDs use the vendor/model form. |
| [Together AI](https://docs.together.ai) | `together` | `https://api.together.xyz/v1/` | `Qwen/Qwen3-Coder-Next-FP8` | `TOGETHER_API_KEY` |  |
| [Fireworks AI](https://docs.fireworks.ai) | `fireworks` | `https://api.fireworks.ai/inference/v1/` | `accounts/fireworks/models/kimi-k3` | `FIREWORKS_API_KEY` | Model IDs use the accounts/fireworks/models form. |
| [GitHub Models](https://docs.github.com/en/github-models) | `github-models` | `https://models.github.ai/inference/` | `openai/gpt-4.1` | `GITHUB_TOKEN` | Uses a GitHub token with the models:read permission. |
| [OpenCode Zen](https://opencode.ai/docs/providers/) | `opencode-zen` | `https://opencode.ai/inference/openai/v1/` | `claude-sonnet-5-5` | `OPENCODE_API_KEY` |  |
| [OpenCode Go](https://opencode.ai/docs/go/) | `opencode-go` | `https://opencode.ai/inference/go/openai/v1/` | `deepseek-v4.1-flash` | `OPENCODE_API_KEY` | Subscription with monthly limits per model. DeepSeek models need the Global region in your OpenCode privacy settings. |
| [DeepInfra](https://deepinfra.com/docs/openai_api) | `deepinfra` | `https://api.deepinfra.com/v1/openai/` | `deepseek-ai/DeepSeek-V4-Flash` | `DEEPINFRA_API_KEY` |  |
| [Novita AI](https://novita.ai/docs/guides/llm-api) | `novita` | `https://api.novita.ai/openai/v1/` | `deepseek/deepseek-v4.1-flash-1017` | `NOVITA_API_KEY` |  |
| [Hugging Face](https://huggingface.co/docs/inference-providers) | `huggingface` | `https://router.huggingface.co/v1/` | `deepseek-ai/DeepSeek-V4.1-Flash` | `HF_TOKEN` |  |
| [Chutes](https://chutes.ai/docs) | `chutes` | `https://llm.chutes.ai/v1/` | `deepseek-ai/DeepSeek-V4.1-Flash-1017` | `CHUTES_API_KEY` |  |
| [Venice](https://docs.venice.ai/) | `venice` | `https://api.venice.ai/api/v1/` | `qwen3-coder-480b-a35b-instruct-turbo` | `VENICE_API_KEY` |  |
| [Avian](https://avian.io/docs) | `avian` | `https://api.avian.io/v1/` | `deepseek/deepseek-v4.1-flash` | `AVIAN_API_KEY` |  |
| [Requesty](https://docs.requesty.ai/) | `requesty` | `https://router.requesty.ai/v1/` | `moonshot/kimi-k3.1-pro` | `REQUESTY_API_KEY` |  |
| [Vercel AI Gateway](https://vercel.com/docs/ai-gateway) | `vercel-ai-gateway` | `https://ai-gateway.vercel.sh/v1/` | `deepseek/deepseek-v4-flash` | `AI_GATEWAY_API_KEY` |  |
| [Nebius Token Factory](https://docs.tokenfactory.nebius.com/) | `nebius` | `https://api.tokenfactory.nebius.com/v1/` | `openai/gpt-oss-120b` | `NEBIUS_API_KEY` |  |
| [Hyperbolic](https://docs.hyperbolic.xyz/docs/inference-api) | `hyperbolic` | `https://api.hyperbolic.xyz/v1/` | `openai/gpt-oss-120b` | `HYPERBOLIC_API_KEY` |  |
| [SiliconFlow](https://docs.siliconflow.com/) | `siliconflow` | `https://api.siliconflow.com/v1/` | `Qwen/Qwen3-Coder-480B-A35B-Instruct` | `SILICONFLOW_API_KEY` | International endpoint; mainland accounts use api.siliconflow.cn. |
| [Featherless](https://featherless.ai/docs/getting-started) | `featherless` | `https://api.featherless.ai/v1/` | `Qwen/Qwen3-Coder-30B-A3B-Instruct` | `FEATHERLESS_API_KEY` | Model IDs use the Hugging Face owner/model form. |

## OpenRouter

OpenRouter is one of the providers Argentum is tested against, with DeepSeek and OpenCode Go.
Every other preset in this list is in the catalog but untested, and the app keeps it on the
Testing tab.

Setup:

1. Make an API key at [openrouter.ai/keys](https://openrouter.ai/keys).
2. Add the `openrouter` preset in Settings > Providers, or run `argentum provider add openrouter`,
   and save the key. Argentum also reads `OPENROUTER_API_KEY`.
3. Open the model picker. Model IDs use the vendor/model form, such as `openai/gpt-5.6`.

What the model list gives Argentum, read from OpenRouter's `GET /api/v1/models`:

- **Free models.** A model is shown as free only when its list entry prices input and output at
  zero. The `:free` ending on an ID is not enough: a `:free` model with a non-zero price is not
  shown as free, and a model with no usable price is not shown as free either. The picker lists
  free models first under a **Free** heading, marks each with a Free badge, and has a **Free only**
  filter. `argentum provider models openrouter` ends a free model's line with `[free]`, lists free
  models first, and takes `--free` to show only them. The `--json` output keeps OpenRouter's order
  and adds `free` and `supports_tools`.
- **Free model limits.** OpenRouter limits free models to 20 requests per minute, and to 50
  requests per day for an account that has bought fewer than 10 credits, or 1,000 per day with 10
  or more. Requests over a limit fail with HTTP 429. OpenRouter sets these numbers and can change
  them: see [openrouter.ai/docs/api-reference/limits](https://openrouter.ai/docs/api-reference/limits).
- **Prompts.** Some free providers behind OpenRouter may keep and use prompts. Do not send
  private code or data to a free model unless you have checked that provider's terms in your
  OpenRouter privacy settings.
- **Tools.** A model whose list does not include `tools` among its supported parameters cannot run
  coding tools. The picker marks it and will not select it, and the runtime refuses it while the model list is loaded.
  A list that does not report supported parameters leaves the model selectable.
- **Thinking.** A model that lists `reasoning` among its supported parameters gets the Low, Medium
  and High levels, or the levels it names itself. Argentum sends them as `reasoning.effort`.
  Off sends nothing, so the model keeps its own default. A compaction summary sends effort `none`.
  A model that does not list `reasoning` gets no thinking levels.
- **Context size.** Read from `top_provider.context_length`, then `context_length`.

Argentum sends two optional headers to openrouter.ai and to no other host: `X-Title: Argentum` and
`HTTP-Referer: https://ag064.eu/argentum`. OpenRouter uses them to name the app. They carry nothing
about you, your computer or your conversation, and redirects are not followed, so they and your key
cannot reach another host. There is no telemetry.

Not supported: OpenCode Zen's free models. OpenCode documents them as available only through the
OpenCode client, so Argentum does not use them.

## On your computer

| Provider | Preset | Default address | Default model | Key variable | Notes |
| --- | --- | --- | --- | --- | --- |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | `llama-cpp` | `local://llama-cpp/` | `Qwen3.5-0.8B-Q8_0.gguf` | None |  |
| [LM Studio](https://lmstudio.ai/docs) | `lm-studio` | `http://127.0.0.1:1234/v1/` | `local-model` | None |  |
| [Ollama](https://docs.ollama.com/api/openai-compatibility) | `ollama` | `http://127.0.0.1:11434/v1/` | `gpt-oss:20b` | None | Local server; no credential is required. |
| [vLLM](https://docs.vllm.ai/en/latest/serving/openai_compatible_server.html) | `vllm` | `http://127.0.0.1:8000/v1/` | `local-model` | None | Local server; use provider save when it does not listen on port 8000. |

## Your own server

| Provider | Preset | Default address | Default model | Key variable | Notes |
| --- | --- | --- | --- | --- | --- |
| [OpenAI compatible](https://platform.openai.com/docs/api-reference/chat) | `openai-compatible` | You give it | `model` | None | Your own server, such as llama-server. You give its address, model, and context size. |

## Rate limits

Argentum reads the rate-limit headers that a provider sends on the replies you
already receive. It sends no request for them.

- OpenAI-style headers: `x-ratelimit-limit-requests`,
  `x-ratelimit-remaining-requests`, `x-ratelimit-reset-requests`, and the same
  three for `tokens`. A reset is a duration such as `6m0s`.
- Anthropic-style headers: `anthropic-ratelimit-requests-limit`,
  `anthropic-ratelimit-requests-remaining`, `anthropic-ratelimit-requests-reset`,
  and the same for `tokens`. A reset is an RFC 3339 time.

`argentum chat` shows the latest values on its status line after each reply,
with how long ago that reply arrived. Limits from a reply rejected with HTTP 429
are read too. The desktop app reads the same values through the usage rows
described below.

For a program that reads them, see `argentum_providers::rate_limits`:

- `latest_rate_limits(endpoint: &str) -> Option<ProviderRateLimits>` returns
  the latest values this process saw from an endpoint. The endpoint is parsed
  as a URL, and a missing trailing slash is ignored.
- `ProviderRateLimits` (in `argentum_domain`) holds optional `requests` and
  `tokens` windows, each with `limit`, `remaining` and
  `resets_at_unix_seconds`, and `observed_at_unix_seconds`.
- `ProviderRateLimits::summary(now_unix_seconds)` gives one line for display.
- `ProviderUsageRow.rate_limits` (sent in `AppEvent::ProviderUsageLoaded`) is
  filled from the profile's endpoint when the usage list is published.

The values are kept in memory for the running process only. They are not
written to the store, logged or sent. A new process shows nothing until a reply
arrives. Argentum does not read subscription usage windows, and a provider that
sends no rate-limit headers shows none.

### OpenCode Go limits

OpenCode Go reports three allowance windows: a rolling 5-hour window, a weekly window and a
monthly window. Argentum reads them from `https://opencode.ai/zen/go/v1/usage` with the
OpenCode Go profile's saved key, and shows the percent used, when each window resets, and a
clear "Limit reached" state. The app reads them when an OpenCode Go profile is selected, when
the Usage tab opens or reloads, after each run finishes, and on a schedule you set in the
Usage tab under "Read again": Off, every 5, 15 or 60 minutes (the default is 15). Reads run in
the background, never two at once, only for the selected OpenCode Go profile and only to
opencode.ai. The tooltip and the Usage tab say when the values were last read, for example
"Read 3 min ago". If a read fails, the last values stay and the note says "Last read 20 min
ago. The latest read failed." The terminal chat follows the same setting while it runs.

The usage rings show the same windows at a glance. There is one small ring for each window,
with a label that is always visible under it: 5h, Wk and Mo. A ring fills as the window is
used, turns to the warning color from 80% and to the danger color when the window refuses
requests. Hover over a ring, or tap it on a touch screen, to see the exact numbers for every
window, for example "Weekly: 18% used, resets in 4d 3h". Clicking with a mouse opens the Usage
tab. The rings sit beside Settings at the foot of the sidebar. When the sidebar is hidden they
move to the status bar, if the status bar is on. They appear whenever the selected provider
reports windows, there is no setting for them, and nothing shows for a provider that does not.
The terminal chat shows the same windows in its footer, for example `5h 42% · wk 18% · mo 6%`,
and the CLI prints them with `argentum provider usage PROFILE_ID`. The OpenCode Go 5-hour window
is the `session` kind.

The rings read a list of windows (label, short label, share used, reset text), so any
provider or custom source that reports windows uses them without a new component.
A key with no Go allowance gets HTTP 403, and Argentum then shows nothing. The reply is size
bounded and read strictly: each percent is clamped to 0 to 100, and a reset time that is not a
valid date is refused. The key goes only in the request's authorization header. Nothing is sent
to anyone but opencode.ai, and there is no telemetry.

### One usage report for every provider

Every provider and every custom source reports usage in one shape, so the rings, the Usage tab,
the status bar, the terminal footer and `argentum provider usage` need no code per provider:

- Windows: each has a kind (`session`, `weekly`, `monthly` or `other`), a label, the percent
  used (0 to 100), whether requests are refused, and an optional reset time.
- A balance (optional): a text with the amount and currency, a short amount for small places,
  and detail lines.

A provider can report windows, a balance, or both. Argentum reads the report for the selected
provider only (OpenCode Go is also read when it is saved but not selected), when it is
selected, when the Usage tab opens or reloads, after each run and on the "Read again" schedule
(Off, 5, 15 or 60 minutes), in the background and never two reads at once. A failed read keeps
the last values and the note says so.

In `--json` output, a window's `kind` is `session` for what used to be called `rolling`
(`rolling` is still read).

### Account balance and plan limits by provider

A provider is recognized by its official host alone: HTTPS, the default port and no credentials
in the address. The saved chat key for the profile is sent as `Authorization: Bearer KEY` (the
same key the profile already uses for chat) to that host and nowhere else. A custom or proxy
endpoint, even one named like the provider, is never asked and never receives the key at these
paths. Redirects are not followed, replies are size bounded, and an amount that is missing or
not a plain decimal is refused, never shown as 0.

| Provider | Request | What it shows |
| --- | --- | --- |
| DeepSeek | `GET https://api.deepseek.com/user/balance` | A total, granted and topped-up amount for each currency (CNY or USD). Two currencies show both. |
| OpenRouter | `GET https://openrouter.ai/api/v1/credits`, falling back to `GET https://openrouter.ai/api/v1/key` for a key that cannot read credits | Credits bought, used and remaining, or the key's own spending limit and use. |
| Moonshot | `GET https://api.moonshot.ai/v1/users/me/balance` | `data.available_balance` as the amount, with the voucher and cash balance in the detail lines. USD. Only keys of the `api.moonshot.ai` platform work. |
| SiliconFlow | `GET https://api.siliconflow.com/v1/user/info` | `data.totalBalance` as the amount, with the gifted (`balance`) and topped-up (`chargeBalance`) parts. The reply names no currency, so no currency symbol is shown. |
| Novita | `GET https://api.novita.ai/openapi/v1/billing/balance/detail` | `availableBalance`, with cash, credit limit, pending charges and outstanding invoices. The reply counts in 1/10000 of a US dollar, and Argentum converts exactly. |
| Vercel AI Gateway | `GET https://ai-gateway.vercel.sh/v1/credits` | The balance and the total used in USD. If `token_pass` is present, a "Token pass" window shows the share used and its reset time, and the tooltip says how much is left. The balance excludes token pass credit. |
| MiniMax coding plan | `GET https://api.minimax.io/backend/account/token_plan/remains_percent` | The interval and weekly windows from `model_remains` (`current_interval_used_percent`, `current_weekly_used_percent`, with `end_time` and `weekly_end_time` in Unix milliseconds). Status 2 shows a full window, and status 3 (no limit) shows no window. A key that is not a coding plan key (HTTP 401 or 403, or `base_resp.status_code` 1003 or 1016) shows nothing and is not an error. |
| OpenCode Go | `GET https://opencode.ai/zen/go/v1/usage` | The 5-hour, weekly and monthly windows, as described above. |

The request shapes and reply fields follow each provider's official API documents (the
MiniMax fields come from its token plan usage rules page). Argentum's tests use local fixtures
and fake servers only. They never call the real services, so a live read with a real key is not
covered by them.

The balance shows beside the usage rings at the foot of the sidebar (in the status bar when
the sidebar is hidden), in the Usage tab, and as `bal $12.40` in the terminal chat footer when
it fits. A provider with a balance and no windows shows only the amount. Hover, click or tap it
for the breakdown and when it was read. `argentum provider usage PROFILE_ID` prints it too.

The key goes only in the authorization header, is never logged or shown, and nothing is sent
anywhere else. There is no telemetry.

### Custom usage sources

A custom usage source shows limits or a balance from an address you choose, in the same rings
and Usage tab, under the name you give it. It is for a gateway, a proxy or a service Argentum
does not know. Add one in Settings under Usage, or with `argentum usage source add`.

Each source has a name, an address and, optionally, a key. The key is saved in the secure
store (never in settings or in logs) and is sent only to the exact host you entered, as
`Authorization: Bearer KEY`.

Argentum sends a `GET` to the address and expects a JSON reply. Both parts are optional, but a
reply with neither is refused:

```json
{
  "windows": [
    { "kind": "weekly", "label": "Weekly", "used_percent": 42.5, "resets_at": "2026-12-20T00:00:00Z" }
  ],
  "balance": {
    "amount": "12.40",
    "currency": "USD",
    "lines": ["Granted: 2.00", "Topped up: 10.40"]
  }
}
```

- `windows` (up to 12): `kind` is `session`, `weekly`, `monthly` or `other` (default `other`);
  `label` is up to 40 characters and defaults to the kind's name; `used_percent` is a number
  from 0 to 100 (rounded to a whole percent, and the ring shows the warning color from 80);
  `resets_at` is optional, either a
  date and time such as `2026-12-20T00:00:00Z` or Unix seconds.
- `balance`: `amount` is a plain decimal, as a string or a number (no exponent, no thousands
  separators); `currency` is optional, 1 to 8 letters or digits, and USD, EUR, GBP, CNY and JPY
  get their symbol while any other code is shown as text before the amount; `lines` are up to 12 detail lines of up to 120
  characters each.
- A value that is malformed or out of range makes the whole reply refused. Argentum never
  turns a bad amount into 0 or a bad percent into a guess.

Rules:

- HTTPS only. Plain `http` is accepted only for `localhost`, `127.0.0.1` and `[::1]`.
- No credentials, query or fragment in the address, and no more than 8 sources.
- Redirects are not followed, so the key cannot be passed to another host.
- The reply is capped at 1 MiB and each read times out after 10 seconds.
- Adding a source is your own explicit action and counts as approved network use for that one
  address. The agent and remote clients cannot add or change sources, and a source is read
  only by the app or the CLI on this computer, never by a model request.
- Reads follow the "Read again" schedule and never run two at once. A source that fails keeps
  its last values and says so. A failed source never stops the others.

### Usage limits during a run

A run uses the same values before each request:

- When a window has 10% or less left, the run shows one warning, and goes on.
- When a window has nothing left and its reset time is known and ahead, the run
  stops before its next request. It does not wait by itself. `argentum chat`
  says so and offers three ways on: send your message again after the reset,
  switch model with `/tiers`, or stop. Waiting still keeps to the goal budgets,
  the spend limit and approvals.
  The desktop app shows the same choices above the composer: Wait and continue,
  Switch model, or Stop. Wait and continue counts down to the reset and then
  sends "Continue." as a new turn, the same way the composer sends one, so goal
  budgets, the spend limit and approvals apply to it. It waits only after you
  choose it, and anything you send first replaces it. Switch model opens the
  model menu; a switch changes no permission. Stop closes the choices and sends
  nothing.
- A 429 whose Retry-After asks for more than 2 minutes stops the run the same
  way, with the reset time from that header.

Argentum never waits for longer than 2 minutes on a provider's Retry-After.

## Thinking levels

The thinking level you choose (the **Thinking** control in the composer, or `/thinking` in the CLI) is
sent to every model that reasons, on every route. Argentum decides per model, from what the provider's
own model list reports or what Argentum's table says:

- **DeepSeek**, and DeepSeek models through OpenCode Go: `reasoning_effort` of `low`, `high` or `max`, with thinking turned on or off. DeepSeek has no medium level, so Medium sends `high`.
- **OpenAI API**, for the GPT-5.6 models: `reasoning_effort` of `none` (Off), `low`, `medium`, `high` or `max`, as each model's page lists them. OpenAI's `xhigh` level is not offered.
- **ChatGPT plan**: `reasoning.effort`, only with a level the model's catalogue entry lists. When the catalogue does not list the level you chose, or the model list has not loaded yet, no effort is sent and ChatGPT uses its default.
- **OpenRouter**: `reasoning.effort`, for a model whose list reports `reasoning` (see OpenRouter below). A model whose list does not report `reasoning` gets no field.
- **Other OpenAI-compatible routes** (OpenCode Zen, OpenCode Go models other than DeepSeek, and custom endpoints): `reasoning_effort` of `low`, `medium` or `high`. Max sends `high`. A model whose list reports effort levels is offered those levels. A model that nothing describes has unknown support: Argentum offers Low, Medium and High and sends the field anyway. If the route answers with HTTP 400 and its message names `reasoning_effort`, Argentum sends the same request once more without that field, and does not send the field to that model again until the app restarts. The memory is in memory only and is never saved. Any other error is not retried this way.
- **MiniMax**: its own reasoning protocol, which Argentum always turns on. It has no effort control, so no level is offered.
- **Anthropic**: Claude 4.6 and newer get `output_config.effort` of `low`, `medium`, `high` or `max`, and decide themselves how long to think. Claude 4.0 to 4.5 get a thinking budget of 2,048, 8,192, 16,384 or 32,000 tokens, never more than half of the output limit. Opus 5 and newer, Sonnet 5.5 and newer and the Fable models cannot stop thinking, so Off is not offered for them; if Off is your default, they get `low`. Claude 3 models and names Argentum does not know get no field. Thinking is billed as output, and Argentum shows Claude's own summary of it.
- **Local models** (llama.cpp and LM Studio): the local runtime keeps its own thinking switch, so no effort is sent and no level is offered.

Off sends nothing on the routes that take a field, so the model keeps its own default. Claude Sonnet 5 and Haiku 5.5 would think by default, so for them Off is sent. A compaction summary asks for no thinking where the provider has a switch for it.

When a Claude model uses tools, Argentum sends its thinking back with the results, as Anthropic signed it, so the model can go on from there. It is kept in memory for that one run, goes only to `api.anthropic.com`, and only to the model and the connection it came from. It is never saved.

Reasoning that a route streams is shown as thinking, whether it comes in the `reasoning_content` or `reasoning` field or inside `<think>` tags in the text. On OpenCode Zen and OpenCode Go, the tags are read the same way as for DeepSeek and MiniMax, so they appear as thinking and not as answer text.

In the desktop app, the model menu above the composer shows the thinking levels of the model in use. It also asks whether a model choice applies to **This session** or becomes the **New default**. A session's own model:

- is another model of the same provider; automatic budgets narrow to the selected model, while explicit and legacy budgets require a model known to hold those limits;
- changes only the model a request names, as a fallback does. The run keeps its provider, budget, spend limit, goal budgets, approvals and permissions;
- is named in run details for each step that used it;
- is kept in memory only. It ends when the session is archived, when you choose a new default model or provider, or when the app closes.

For the local runtime, the menu also lists the hardware presets. The one that suits this computer applies until you choose another.

## Retries

A request that fails with a transient answer (HTTP 429, 503, or 529 where the
provider uses it for overload) is retried up to 6 attempts in all. Each wait is
shown as "Retrying in 12s, attempt 2 of 6" in `argentum chat` and in the
Requests view. A provider's Retry-After is honored up to 2 minutes; without one,
the wait grows from about half a second to 5 seconds. The waits of one request
add up to at most 5 minutes.

A 429 that reports the account is out of spend, plan or quota (for example
`insufficient_quota`, billing, credit, or a usage limit) is never retried. Nor
is a spend limit you set in Argentum.

## Model lists and refresh

The model picker shows the list the provider returned most recently. Argentum asks the
provider again in three cases:

- When the app starts, for the selected provider.
- When the model picker opens. A list loaded less than five minutes earlier is reused,
  so opening the picker again does not ask the provider again.
- When you press **Refresh** in the picker or in Settings > Providers. Refresh always
  asks, and it is the only way to reload a list sooner than five minutes.

If a refresh fails, the picker keeps the last list that loaded and says that the refresh
failed. Nothing else changes. The last list is kept while the app runs; lists are not
saved between runs, so a failed refresh right after start shows no list until one loads.

Each model in the list can show the build the provider publishes behind its ID:

- **released** is the release date the provider gives for that build.
- **build** is the canonical ID the provider gives for it.

Some providers keep one model ID and point it at a newer build. OpenCode did this with
`deepseek-v4.1-flash`: the ID stayed the same, and its name and release date changed
to the 1214 build on 2026-12-14. The build line shows that change, so the picker does
not look unchanged. The name shown is the name the provider gives. The provider's
catalogue is read from `https://opencode.ai/zen/v1/models` and
`https://opencode.ai/zen/go/v1/models`.

The list is requested only from the provider you configured, with the credential you
saved for it. The CLI shows the same identity with `argentum provider models` and
`argentum provider refresh`. See [CLI_GUIDE.md](CLI_GUIDE.md).

## Fallback model

When a model answers that it is overloaded, or that it does not exist or is
retired, the run moves once to another model configured on the same provider
profile: the selected model if the run was on a tier's model, otherwise the
models of your tiers on that profile. The run shows the change in its run
details and as a notice. Only models with a known context window that holds the
run's limits are used, as tiers are.

Argentum never falls back to another provider. Permissions, approvals and the
project policy do not change when the model does.

## Run budgets

A run stops at the token budget or the time budget you set for the project:
the default is 10 million tokens (input plus output, as the provider reports
them) and 2 hours. Set them with the owner's settings, never from a prompt or
from a JSONL client. A budget that is reached stops the run before its next
request, and the run says which budget it was. The number of requests in a run
stays bounded by the run's stored context, so no budget raises it beyond that.
Cost budgets are not offered yet, because Argentum has no price table it can
rely on.

## Session usage and estimated cost

The desktop app's Usage panel shows the open session's tokens by model, how
much input the provider read from its prompt cache, and a cost estimated from
prices you type for each model, per million tokens of input, cached input and
output. Prices are saved on this computer only. Argentum never fetches them and
never sends them anywhere, and a model without a price is left out of the
estimate, which then says so. Providers bill by their own rules, so the
estimate can differ from your bill. A price changes no limit and grants
nothing.

The context meter shows how much of the model's context the session uses, how
much is left, and how many tokens remain before the run compacts its context.
The compaction point is the same rule the run uses to admit a request: the
request, its uncertainty allowance and the output reserve must fit the usable
context. It is known after the session's first request in this launch.

## Token counts

Argentum sizes each request before it is sent. Where a provider's tokenizer is
available offline, the request is counted with it:

- OpenAI's own endpoint (`api.openai.com`) with a GPT-4o, GPT-4.1, GPT-5 or
  o-series model: `o200k_base`. GPT-4 and GPT-3.5 Turbo: `cl100k_base`. The
  tokenizers are embedded in the build (the `tiktoken-rs` crate). Nothing is
  downloaded at runtime.
- The count is of the whole serialized request, JSON syntax included, so it
  does not understate the text the model sees. The owner's uncertainty
  allowance still applies.

Every other provider, and any other model name, keeps the byte-based estimate.
The accounting says which method it used: a method that starts with `exact_`
is counted, and `estimated_` is an estimate.

## Not supported

These need a sign-in scheme other than an API key, so they are not available yet.

| Provider | Reason |
| --- | --- |
| Amazon Bedrock | Requires AWS SigV4 credentials; not an OpenAI-compatible endpoint. |
| Google Vertex AI | Requires Google service-account credentials; not an OpenAI-compatible endpoint. |


### Hosted model context defaults

For an HTTPS OpenAI-compatible route, selecting a model does not require typing
a token budget. Argentum uses the selected endpoint/model's reported window and
output limit, bounded by any built-in adapter ceiling. If the catalog omits the
window and the adapter does not know the model, Argentum uses a **provisional
client cap**, not a claim about the model (16,384 tokens, at most 2,048 output).
Refreshing the model list updates automatic budgets; manual budgets and older
saved declarations are preserved. For a legacy declaration, use **Use defaults**
to opt into automatic updates. Models with a smaller real window can still reject
a request. Local engines retain their loaded-context checks.

In the desktop provider settings, enable **Advanced context controls** to edit
limits, use the context command in the palette, or reset to the model defaults.
Hiding advanced controls only locks editing; it does not erase a saved override.
