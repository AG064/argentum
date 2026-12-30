---
name: release-notes
description: Writes release notes or a changelog entry from the Git history, in words for the people who use the program. Use when asked what changed, or before a release.
license: AGPL-3.0-only
---
# Release notes

The reader uses the program and wants to know two things: what is better for me, and what do
I have to do. They do not care how it was built.

## 1. Collect

- Find the last release: `git describe --tags --abbrev=0`. Ask if there is no tag.
- Read everything since then: `git log --no-merges LAST..HEAD`, with the pull requests and
  issues it names.
- Look at the changes themselves where a message does not say what a user would notice.
- Look at how earlier notes were written, and keep their form and language.

## 2. Choose

Keep what a user can see, has to do, or was waiting for. Leave out refactoring, tests, build
changes and bugs that were never in a release. Put several commits about one thing into one
entry.

## 3. Write

- Start with the one or two changes that matter most, in a sentence each.
- Then what has to be done when updating: a setting that moved, a format that changed, a
  thing that is gone. If there is nothing, leave this part out.
- Then the rest in groups such as New, Better and Fixed.
- Each entry says what the reader can do now, or what no longer goes wrong. "Large files open
  at once" and not "Refactor the loader to stream chunks".
- For a fix, name what people saw: "Search no longer misses the last line of a file."
- Thank people from outside the project by the name they use there.
- No praise, no "various improvements". If a number is in it, it was measured.
- Say what is known not to work yet.

## 4. Check

- Every entry can be traced to a commit. Try the ones you are unsure about.
- Every change that could break something is listed.
- A security fix is described only as far as it was already made public. Ask when you do not
  know.

Show the text and wait. Tagging, publishing and sending are for the person to decide.
