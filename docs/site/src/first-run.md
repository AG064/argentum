# Quickstart

From the first start to a first change in about five minutes. You need a project folder
and one of these: a ChatGPT plan, a key for a model provider, or a graphics card with
8 GB of memory or more for a model of your own.

## 1. Answer the first questions

Argentum asks one thing at a time. The picture beside the questions fills in as you go.
Every page after the first can be skipped, and what you skip is offered again when it is
needed.

![Choosing a project folder on the first start](images/start-folder.webp)

| Page | What to choose |
| --- | --- |
| Folder | **Open a project folder**, or **Start in a new folder**, which makes one in your Documents |
| Model | A ChatGPT plan, a model on this computer, or a provider with a key. See [choose a model](providers.md) |
| Permissions | What the agent may do without asking. **Guided** asks before each change and is a good start |
| Other apps | Servers, skills and commands you already have in Claude Code, Codex or OpenCode. The page is left out when there are none |
| Look | A theme, the text size, and how much the window shows |

The agent works inside the folder you chose. It never uses the folder that Argentum is
installed in.

![Choosing what the agent may do without asking](images/start-permissions.webp)

## 2. Ask for something small

Type into the message box and press Enter, for example:

```text
What does this project do, and how do I run its tests?
```

Reading files needs no permission, so the answer comes without a question. While the
agent works you see each step. Afterwards the steps fold into one line above the answer.

## 3. Let it change a file

```text
Add a test for an empty input file and run it.
```

In Guided, the agent asks before it edits a file and before it runs a command. Read what
it shows and choose **Allow once**, **Always allow** or **Deny**.

![A question before a command runs](images/approval.webp)

## 4. Look at the result

Under the answer stands a card with every file that changed. **Review** opens the
differences, and **Restore** puts a file back. See [review and undo](changes.md).

## Next

- [Find your way around](window.md) the window.
- [Permissions and approvals](policy-and-approvals.md): fewer questions without giving
  everything away.
- To see these pages again: **Settings > General > Set up again**.
