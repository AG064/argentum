# Long chats and limits

A model can only take in so much text at once. Argentum keeps a chat inside that limit by
itself, so one chat can go on for as long as you like.

## How full it is

The ring under the message box fills as the chat grows. Click it for the numbers. The
**Context** tab of the side panel shows what fills it: messages, files, tool results.

![What fills the context](images/context.webp)

## Summaries

When a request reaches 80 percent of what the model can hold, Argentum first shortens old
tool results and then has the model write a summary of the older messages. The chat itself
keeps every message. A line marks the place, and opens the summary.

- **Settings > Models > Summarize older messages at** changes the share, from 20 to 95
  percent. A lower number keeps requests small and quick. A higher one keeps more of the
  chat word for word. **With one model at** gives a single model its own share.
- **Summarize now** in the Context tab does it at once.
- The same tab lists the largest messages. The model no longer reads one that you leave
  out, and it stays in the chat.

### Summarize only a part

1. Point at one of your messages and open **More for this message**. On the phone, press the
   three dots under it.
2. Choose **Summarize up to here** for everything before it, or **Summarize from here on**
   for the message and everything after it.
3. Write what must stay in detail, such as names or numbers, or leave it empty. Press
   **Summarize**.

A line in the chat says how many tokens it saved. **Undo** on that line lets the model read
the messages again. Each summary is a request to the model, so it can cost money.

## Come back to a chat

When you come back to a chat after four hours, a short **Recap** stands above the message
box: what was done, what is blocked, and what comes next. It takes one extra request. **Settings >
Models > Recap after time away** changes the time or turns it off, and the menu of a chat
writes one whenever you want.

## Limits

| Limit | Where |
| --- | --- |
| Tokens and time of one run | **Settings > Usage and limits > A run stops at** |
| Tokens in a month, for each provider | **Settings > Models**, the page of the provider, **Monthly limit** |
| A whole goal | In the [goal](goals.md) itself |

At a monthly limit no more requests go to that provider until you raise it or the month
ends. **Usage and limits** shows the tokens of each day, the cost where a price is known,
and what your provider still allows.

![Usage and limits](images/usage.webp)

## If Argentum does not know the size of a model

It asks **How much can the model hold?** the first time you use it. The number is in your
provider's documentation. You can change it later on the page of the provider, under
**Context size**.

In a terminal, `argentum compact --at 70` sets the share, `--model-at 60` sets it for the
model in use, and `argentum context --json` shows how close each limit is.
