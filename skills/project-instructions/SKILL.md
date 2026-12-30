---
name: project-instructions
description: Writes or tidies AGENTS.md, the file that tells coding agents how a project works. Use when asked to set up a project for agents, or when agents keep making the same mistake in it.
license: AGPL-3.0-only
---
# Project instructions

`AGENTS.md` is read before every task, so each line in it costs attention every time. It
holds what an agent cannot see in the code and would get wrong without it.

## 1. Find out what is true

- Read the README, the build files, what the continuous checks run, and the last twenty
  commits.
- Run the commands for building, testing and formatting. Write down the ones that worked,
  just as you typed them, and how long they take if that is more than a minute.
- Look for rules that are already written, such as `CONTRIBUTING.md`, or the instructions of
  other agents.
- Ask the person what goes wrong most often. That is the most useful part of the file.

## 2. Write

Use only the sections that have something to say:

- **What this is:** two sentences, and where the important parts are.
- **Commands:** build, test everything, test one thing, format, run.
- **Rules:** what is done differently here than elsewhere, each with its reason in a few
  words.
- **Do not touch:** generated files, old folders, published formats.
- **Before you say it is done:** what has to pass.

Write each rule so that one can see whether it was kept. "Run `npm test` before every
commit" and not "Test well". Stay under a hundred lines, and link to longer documents.

## 3. Leave out

- What any good programmer does anyway.
- What the code, the formatter or the linter already says.
- Lists of all files, and descriptions that are wrong after the next change.
- Passwords, keys, and private names or addresses.

## 4. When the file is there already

Change only what is wrong or missing, and keep the words of the person. Test every command
in it. Name rules that contradict each other and ask which one holds. Show what you would
remove, and why, before you remove it.

A larger project can have an `AGENTS.md` in a folder, for what is true only there.
