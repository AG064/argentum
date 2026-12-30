---
name: review-changes
description: Reviews a change before it is committed or merged. Use when asked to review, check or look over a diff, a branch, a commit or a pull request.
license: AGPL-3.0-only
---
# Review a change

Find what would go wrong if this change went in as it is. A short list of real problems is
worth more than a long list of remarks.

## 1. Know what it should do

- Read the request, the commit messages and the issue, if there are any.
- Say in one sentence what the change is for. If you cannot, ask before you go on.
- Take the whole change: what is staged, what is not, and new files Git does not know yet.
  For a branch, compare with the point where it left the main branch.

## 2. Read the code around it

A diff hides what it breaks. For every changed function, find who calls it. For every
changed type, setting, file format or message, find who reads it. Look at the tests that
cover it.

## 3. Look for what goes wrong

- **Wrong result:** empty input, zero, the last element, very large input, text that is not
  ASCII, time zones, two things at the same time.
- **Failure:** what happens when the file is missing, the network is gone, the disk is full
  or the user cancels. Is anything left half done? Is an error swallowed?
- **Safety:** input from outside that reaches a command, a path, a query or a page. Secrets
  in code or logs. A check that was removed or moved.
- **Old data:** files, databases and settings that were written before this change.
- **Missing part:** a second place that needs the same change, a test, the documentation.

## 4. Prove it

For each problem, name an input or a situation and the wrong result it gives. Run a test or
a small program if you can. Drop what you cannot explain in this way, or say plainly that
it is a guess. Do not report style that a formatter would settle.

## 5. Report

Start with the answer: can it go in, or what has to change first. Then one entry for each
problem, the worst first:

- the file and line
- what goes wrong, and when
- the smallest fix

End with what you did not check. If you found nothing, say so and stop. Change no code
unless you were asked to.
