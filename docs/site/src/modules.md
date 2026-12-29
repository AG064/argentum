# Marketplace

The Marketplace has everything that can be added to Argentum: modules, MCP servers,
skills, models for your own computer, and themes. Open it in the sidebar, or press
`Ctrl K` and type what you look for.

![The Marketplace](images/marketplace.webp)

| Kind | What it is |
| --- | --- |
| Module | A part of Argentum that is off until you want it, such as web search or voice |
| MCP server | Tools of another program or service, such as GitHub |
| Skill | Instructions for one kind of work, such as testing a web app |
| Model | A model that runs on this computer |
| Theme | Colors and the look of the window |

## Add something

1. Open its page. It shows what it does, who makes it, its license, what it costs, and
   everything it **can reach**.
2. Press **Get** or **Turn on**. If it needs a key, Argentum asks for it. Keys go to the
   credential store of your system and are never shown again.
3. Read the question once more and confirm.

![What a module can reach](images/marketplace-item.webp)

Getting something never turns it on, and turning it on gives it no permission. What it
does still asks as your [permissions](policy-and-approvals.md) say.

## Look after what you have

**Installed** lists everything you added, with updates on top. **Update all** takes only
updates that can reach no more than before. The others show what is new and wait for your
yes. Removing something and turning something off can be undone.

## The modules

| Module | What it adds |
| --- | --- |
| Web search | The agent finds pages. See [web search and web pages](web.md) |
| Web pages | The agent reads a page as text |
| Web requests | The agent calls a web API. You see the method, the address and the body first |
| Page reader | You read web pages beside the chat, as text |
| Images | You attach pictures to a message, for a model that reads them |
| Voice input, Read aloud | You talk, Argentum talks back. See [voice](voice.md) |
| Computer use | The agent works in your other apps. See [computer use](computer-use.md) |
| Helpers | The agent hands out parts of a task. See [several chats at once](worktrees.md) |
| Code checks | The agent sees the errors and types an editor would show, from the language servers on this computer |
| Widgets | Small cards that the agent makes. See [widgets](widgets.md) |
| Hooks | Your own commands run before or after a step |
| Learn from corrections | Tries new instructions on past mistakes before you use them |

## Add your own

**Add your own** takes an MCP server by its address or command, and a skill from a folder.
Skills of a project live in `.agents/skills`.

In a terminal, `argentum market` does the same as this page.
