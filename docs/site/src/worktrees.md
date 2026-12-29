# Several chats at once

Several chats can work side by side. In a Git repository each one can have a copy of the
project of its own, so they never write to the same files and yours stay as they are.

## Give a chat its own copy

1. Start a new chat. Under the message box it says **Project folder**.
2. Click it and choose **New worktree**.
3. Send your message. The copy is made with it, on a branch of its own, with the project
   as it is at that moment.

![Choosing where a new chat works](images/worktree.webp)

To make this the rule for every new chat, set **Settings > General > Projects > New chats
work in**.

## Get the work back

Click the name of the branch under the message box:

| Choice | What it does |
| --- | --- |
| Bring changes into the project | Writes them into your files. Your branch and what you staged stay as they are. **Undo** is offered |
| Take the changes back | Removes them again, unless you edited these files since |
| Open the folder | Shows the copy |
| Remove the folder | Deletes the copy. The branch stays, and the next message makes the folder again |

If you and the chat changed the same lines, the files are named and nothing is written.

## Good to know

- Files that Git ignores, such as installed packages, are not copied, and they are deleted
  with the folder.
- MCP servers, skills and widgets still work in the folder of the project.

## Let one chat split its work

With **Helpers** from the [Marketplace](modules.md), the agent can hand out parts of a task
to up to four helpers that work at the same time. Each one has a context of its own and
gives back one answer, so the chat stays short. A helper can never do more than the chat
itself, and its questions come to you like all others.

In a terminal, `argentum run --worktree --prompt TEXT` begins such a chat.
