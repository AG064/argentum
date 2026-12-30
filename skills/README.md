# Skills

Instructions for one kind of work each, written for coding agents. Argentum brings them
along: find them in the **Marketplace** under Skills, or with `argentum market search skill`.
Turning one on copies it into `.agents/skills` of the project.

| Skill | What it does |
| --- | --- |
| [review-changes](review-changes/SKILL.md) | Finds what is wrong with a change before it goes in |
| [find-the-cause](find-the-cause/SKILL.md) | Finds the cause of a bug before anything is changed |
| [release-notes](release-notes/SKILL.md) | Writes what changed, for the people who use the program |
| [project-instructions](project-instructions/SKILL.md) | Writes or tidies `AGENTS.md` |
| [write-a-skill](write-a-skill/SKILL.md) | Turns a way of working into a skill |
| [design-a-widget](design-a-widget/SKILL.md) | Plans and builds a widget for the Argentum window |

Other agents that read `SKILL.md` files can use them too. All but the last need nothing from
Argentum.

## Change one or add one

- One folder for each, with the name of the skill. The rules for the file are in
  [write-a-skill](write-a-skill/SKILL.md).
- The list is `own_skills` in `crates/argentum-view/src/market/catalog.rs`. Give a changed
  skill a new version there, or nobody who has it gets the change. A test compares the
  checksums and says so.
- Names and descriptions in the list are translated in `crates/argentum-view/languages`.
