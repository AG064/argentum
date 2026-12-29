# Review and undo

Everything the agent changes is recorded, so you can look at it and take it back.

## After an answer

One card under the answer lists what the run changed.

![The card with everything a run changed](images/changed.webp)

- **Review** opens the differences of all files in the side panel.
- **Restore** puts one file, or all of them, back to how it was before the run. If you
  edited a file since, Argentum says so first.
- Other actions have a row of their own with **Undo**: a commit, a new branch, a switch to
  another branch, staged files, and changes to Argentum's settings.

Undo never loses what came later. If a commit was already pushed or a branch has newer
commits, everything stays as it is and one sentence says why.

Commands, web requests and actions in other programs have no Undo, because Argentum
cannot take them back. That is why they ask first.

## The Changes tab

`Ctrl .` opens the side panel. **Changes** shows the files of this chat, and below them
everything that Git sees as changed in the project.

![Differences in the side panel](images/changes.webp)

If Argentum was closed in the middle of a change, the tab lists it under **Interrupted
changes** and offers to put the files back.

## Go back in a chat

Click a sent message and choose **Edit and send again**. The row above the message box
says how many messages and which files go back with it, and one click returns them. You
can also choose **Continue in a new chat** on any answer, which leaves this one as it is.

## Next

[Several chats at once](worktrees.md) keeps the work of a chat apart from your own files.
