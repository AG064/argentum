# Permissions and approvals

Your permissions decide what the agent may do. They are saved for each project and
checked on every action. Nothing the model writes, no web page and no module can change
them or add to them.

## Choose a mode

Click the permissions under the message box, or open **Settings > Permissions**.

![The permissions of a project](images/permissions.webp)

| Mode | What it does |
| --- | --- |
| Observe | Reads, changes nothing |
| Guided | Asks before each change and each command. The default |
| Automatic | Changes files in the project without asking. Asks for commands, the network and other apps |
| Full access | Asks nothing and reaches everything your account can reach |

**More modes** has three others: Supervised asks when something is risky, Verification
edits files and runs the checks you approved, and Developer asks nothing but keeps files
in the project.

Full access and Developer need a second yes, because commands then run without anybody
looking at them first. Only you can choose a mode, at the computer or phone Argentum runs
on. Paired devices and scripts cannot.

## Answer a question

When something needs your yes, the question stands above the message box. It shows
exactly what will happen: the whole command, the difference in a file, or the address.

![A question before a command runs](images/approval.webp)

| Answer | What it covers |
| --- | --- |
| Allow once | This one action |
| Always allow | Exactly this command, website or tool, in this project, from now on |
| The arrow beside it | Everything of the same kind in this run or in this chat, for example every command |
| Deny | The action does not run. The agent is told and goes on without it |

- A changed command, argument or address asks again.
- The question never takes the keyboard while you type.
- You can look at another chat first. A chat that waits for you is marked in the list of chats.

## See and take back what you allowed

**Settings > Permissions > Always allowed** lists every standing yes by project, with
when it was last used. Search it, filter it, and revoke one, all of a program, or all of
a project. **Undo** is offered each time.

![What is always allowed](images/always-allowed.webp)

## Turn a single tool off

**Settings > Permissions > Every tool** has a switch for each tool. Turning one off never
takes a question away. Turning one on yourself makes a mode of your own, **Custom**, in
which what is on runs without asking. **Back to Guided** ends it.

## What holds in every mode

- File tools stay inside the project folder, except in Full access.
- The agent cannot change your permissions, your keys, your limits or your paired
  devices.
- Turning on a module gives it no permission. What it does still follows the mode.

More detail is in the [security model](security.md).
