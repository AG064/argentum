# Goals

A goal is one sentence that should be true at the end. The agent keeps working on it, run
after run, until your checks pass, you confirm it, or a limit is reached.

## Set a goal

1. Press the plus beside the message box and choose **Goal**.
2. Answer **What should be true at the end?**, for example "Importing a large file takes
   less than five seconds".
3. Choose what counts as done: a check, such as the tests of the project, or
   **I confirm it myself**.
4. Set how much time and how many tokens it may use, and press **Start**.

![Setting a goal](images/goal.webp)

Without a check, the agent can only say that it is done, and the row asks you to confirm.

## While it works

The row above the message box shows how far the limits are used. **Pause** stops after the
step under way, **Continue** goes on, and you can **Edit** the goal in between. Limits only
narrow what your permissions allow, and the agent cannot raise them.

![A goal at work](images/goal-row.webp)

## When it stops

The row says why, for example that the time is used up, that a check does not pass, or
that a step needs your permission. Change what is missing and press **Continue**. What was
used so far still counts.

## In a terminal

```powershell
argentum goal set --objective 'Migrate the parser and keep the tests passing' --token-budget 1000000 --tool-budget 200 --time-budget 3600
argentum goal status --json
```

`--time-budget` is in seconds. Everything a goal can do is in
[Goals](https://github.com/AG064/argentum/blob/development/docs/GOAL_ACCOUNTING.md) and
[Staged goal delivery](https://github.com/AG064/argentum/blob/development/docs/NATIVE_DELIVERY.md).
