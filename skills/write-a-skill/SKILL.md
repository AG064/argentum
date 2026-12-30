---
name: write-a-skill
description: Turns a way of working into a skill that an agent can follow again. Use when asked to write, improve or shorten a skill, or to remember how a kind of task is done here.
license: AGPL-3.0-only
---
# Write a skill

A skill is a folder with a `SKILL.md` in it: instructions for one kind of work, read only
when that work comes up. It is worth writing when the same explanation was needed twice.

## 1. Learn the work

- Do the task once with the person, or read how it was done last time. Write from what
  really happened, not from what should happen.
- Note where you were corrected. Those corrections are the skill.
- Ask what a good result looks like, and what must never happen.

## 2. Write the file

Put it in `.agents/skills/NAME/SKILL.md`. The name has lowercase letters, digits and single
hyphens, and is the same as the name of the folder.

```markdown
---
name: weekly-report
description: Writes the weekly report from the issues that were closed. Use when asked for the weekly report or a summary of the week.
---
# Weekly report
```

- **The description decides whether the skill is ever read.** Say what it does and when to
  use it, in the words the person would use. Keep it under 300 characters.
- Write steps in the order they are done, each one an instruction.
- Give the reason where a step looks strange. A reader who knows why handles the case you did
  not think of.
- Show one good example of the result. That says more than a page of rules.
- Say how to check the result, and when to stop and ask.
- Leave out what a good agent does anyway. Stay under 150 lines.
- Put long tables, templates and scripts into files beside it, and say when to open each.
- No passwords, keys or private data. A skill gives no permission: what it asks for is still
  asked for.

## 3. Try it

Give a fresh chat three requests: one that clearly fits, one worded differently, and one that
is close but does not fit. The skill should be used for the first two and not for the third.
Where the result is wrong, change the skill and not the request.

In Argentum a new or changed skill is off until the person turns it on in the Marketplace.
