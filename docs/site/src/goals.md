# Goals

A goal is one sentence that should be true at the end. The agent keeps working on it, run
after run, until your checks pass, you confirm it, or a limit is reached.

## The quick way

Write `/goal` and then what should be reached, and send it:

```text
/goal Importing a large file takes less than five seconds
```

The agent starts at once and goes on until it says that the goal is reached. There is no
limit, so every run can cost money until then. The line on the message box shows the goal.
This works in the window, on the phone and in the terminal.

## With limits and checks

1. Press the plus beside the message box and choose **Goal**.
2. Answer **What should be true at the end?**, for example "Importing a large file takes
   less than five seconds".
3. Choose what counts as done: a check, such as the tests of the project, or
   **I confirm it myself**.
4. Set how much time and how many tokens it may use, and press **Start**.

![Setting a goal](images/goal.webp)

Without a check, the agent can only say that it is done, and the line asks you to confirm.

## While it works

The line on the message box shows the goal and how much of its limit is used. Press it to
see what the agent said and every number. **Pause** stops the work at once, **Continue**
goes on, and you can **Edit** the goal in between. Stopping a run pauses the goal too.
Messages that you send in the meantime go first and count against the goal. Limits only
narrow what your permissions allow, and the agent cannot raise them.

![A goal at work](images/goal-row.webp)

## When it stops

The line says why, for example that the time is used up, that a check does not pass, or
that the last runs changed nothing. Change what is missing and press **Continue**. What was
used so far still counts.

## Words

| Write | To |
| --- | --- |
| `/goal` | See the goal, or set one |
| `/goal pause`, `/goal resume` | Pause it and go on |
| `/goal confirm` | Agree that it is reached |
| `/goal clear` | Take it away |

## In a terminal

`/goal` works the same in `argentum chat`. Outside a chat:

```powershell
argentum goal set --objective 'Migrate the parser and keep the tests passing' --token-budget 1000000 --tool-budget 200 --time-budget 3600
argentum goal status --json
```

`--time-budget` is in seconds. Everything a goal can do is in
[Goals](https://github.com/AG064/argentum/blob/development/docs/GOAL_ACCOUNTING.md) and
[Staged goal delivery](https://github.com/AG064/argentum/blob/development/docs/NATIVE_DELIVERY.md).
