# Troubleshooting

## Windows warns when I run the installer

The Windows files are not signed yet. Choose **More info**, then **Run anyway**. To check
the file first, compare `Get-FileHash FILE` with the line in `SHA256SUMS.txt` from the same
release.

## A message says that Argentum cannot open its window

Update the driver of your graphics card and restart the computer. The command line works
without a window: `argentum chat`.

## "Argentum is already open"

Only one Argentum can use the data at a time, and `argentum chat` in a terminal counts too.
Close the other one and try again.

## Nothing answers

The row above the message box says why, with a button that helps:

| It says | What to do |
| --- | --- |
| Connect a model to start | [Add a provider](providers.md) or get a [local model](local-models.md) |
| A provider has no key | **Add the key** |
| A local model is not running | **Start** |
| The provider did not accept the key | Replace the key in **Settings > Models**, on the page of the provider |
| The balance is not enough | Top up at the provider, or choose another model |
| Your monthly limit is reached | Raise **Monthly limit** on the page of the provider |

## Argentum asks how much the model can hold

Neither the provider nor Argentum knows it. The number is in the documentation of the
model, often as "context window".

## Answers get worse in a long chat

Press **Summarize now** in the **Context** tab of the side panel, or begin a new chat. See
[long chats and limits](compaction-and-budgets.md).

## A goal stopped

Its row says why. See [goals](goals.md).

## A server or skill does not turn on

Its page in the Marketplace says what is missing, such as Node.js or a key. If its program
or text changed since you agreed to it, Argentum shows the new one and asks again.

## After a crash

Argentum looks after itself at the next start: what was interrupted is marked, open
questions are closed, goals pause, and nothing is repeated by itself. If a file change was
cut off, the **Changes** tab offers to put the file back.

## On Android, it opened its own folder instead of mine

The access to all files was turned off, or the folder is gone. Turn the access on in the
settings of Android and open the folder again under **Settings > General > Projects**.

## Check everything at once

```powershell
argentum doctor --workspace $ws --database $db --json
```

It only reads, contacts nothing, and says what is missing.

## Report a problem

**Settings > General > Help > Report a problem** opens a form on GitHub with the version and
your system, and nothing else. You send it there. **Export** in the menu of a chat writes
the chat into a file with keys and known secrets left out. Read it before you share it.

You can also write to contact@ag064.eu. Security problems go through the private way in the
[security policy](https://github.com/AG064/argentum/blob/development/SECURITY.md), not a
public issue.
