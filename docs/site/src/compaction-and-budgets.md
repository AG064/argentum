# Compaction and budgets

Every model has a limit on how much text it can take in at once, its context.
Long sessions fill it. Argentum gives you three tools to stay in control: the
context meter, compaction, and token limits.

## Watch the context meter

Turn on the **Context meter** module in Settings > Modules. It is the ring next
to the send button. It shows how full the context was on the latest turn, and the tokens the
session used, when the provider reports them. Hover over it for
the numbers. It turns amber, then red, as the context fills.

![The context meter when the context is getting full](images/context-meter.png)

## Compact a session

Compaction replaces the older part of the conversation with a summary for the model,
so one session can go on for as long as you like. The chat itself keeps every message
and every tool call: scroll up to read back to the first one.

Argentum compacts by itself. When a request fills 80 percent of the model's context
window, it first shortens old tool output, which needs no model call, and then writes
a summary if the request is still that full. The next summary builds on the last one.
Change the percentage, from 20 to 95, for each project:

- **In the app:** Settings > Limits, **Compact at, percent of the context window**.
- **From the command line:** `argentum compact --at 70 --json`.
- **In `argentum chat`:** `/compact at 70`.

A lower number costs more summaries and keeps requests smaller and faster. A higher one
keeps more of the conversation word for word. A run that fills the window by itself
shortens its own oldest tool output and goes on. If you change to a model with a smaller
window, the session is summarized in a few steps to fit it.

The size of a request is estimated before it is sent, and corrected with the token count
the provider reported for the one before. The first request of a model has only the
estimate.

To compact at any moment:

- **In the app:** open Settings > Diagnostics, find **Context**, press
  **Compact**, then **Confirm**. Turn on **Turn compaction off afterwards** if you
  want the full history back for the next turn.
- **In `argentum chat`:** type `/compact`. `/compact deactivate` turns the summary
  off without calling a model.

Compaction uses the selected model, so it uses tokens too. A manual compaction does
not count against a [goal](goals.md) unless you run
`argentum compact --goal GOAL_ID --json`.

## Set the model's token budget

Each model needs a token budget before it can run. For models whose context limit
Argentum knows, such as DeepSeek and MiniMax M2, it is set for you. A provider's model
list reports a model's context size and there is no built-in limit, Argentum uses that
size to set the budget. Your own setting always wins. For any other model, set the budget in
Settings > Providers > **Budget and context**, or from the command line:

```powershell
argentum provider budget PROFILE_ID --limits TOTAL,INPUT,MAX_OUTPUT,REQUESTED_OUTPUT,UNCERTAINTY
```

The five values are the total context, the input limit, the maximum output, the
requested output and a margin for counting error. Take them from your provider's
documentation. A budget belongs to one profile, model and address, so set it
again when you change the model.

## Compaction and the request bounds

A request also has bounds on its bytes and messages, which protect the local store and
the provider. They grow with the model's window: 4 bytes of history for each token of it,
at least 512 KiB and at most 4 MiB, and 512 to 4,096 messages. Compaction starts before one
of them is reached, too. `argentum context --json` shows how close each bound is, in
`limits`, and the closest one in `closest_limit`.

## Output limit

The maximum output is part of the budget. If the provider's model list gives an output
limit, Argentum refuses a larger maximum before sending, and says what the limit is.
A model's default output is 32,768 tokens, or more when its list allows more, up to
65,536, because reasoning uses the output. When reasoning uses the whole output limit,
the reply stops with `reasoning used the whole output limit`. Raise the output limit in
the budget to let the reply follow the reasoning.

## Set a monthly token limit

The **Usage** module shows the tokens each provider reported this calendar month
(UTC), and takes a monthly token limit per provider.

![The Usage panel](images/usage.png)

1. Turn on the Usage module and open it.
2. Type a number in **Monthly token limit** next to the provider and press
   **Save**.
3. From 80% of the limit, the row warns. At the limit, new requests to that
   provider stop with `spend_limit_reached` until next month, or until you raise
   the limit or press **Clear**.

The limit is in tokens, not money, and counts replies and compaction summaries.
It is stored per project and provider. It cannot be set over JSONL or from a
paired device.
