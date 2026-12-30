---
name: design-a-widget
description: Plans and builds a widget for the Argentum window that is worth its place. Use when asked for a widget, a dashboard, or to keep something in view, such as tests, builds or issues.
license: AGPL-3.0-only
---
# Design a widget

A widget is looked at for a second, many times a day. It answers one question, such as "Do
the tests pass?".

You need the `widgets` tool. If it is missing, ask the person to turn on Widgets in the
Marketplace.

## 1. One question

- Ask yourself what the person would do differently after a look. If nothing, it needs no
  widget.
- List the widgets that are there. Changing one is often better than adding another.

## 2. Where the values come from

Take the first of these that has them:

1. `argentum`: chats, tokens, changed files and the goal, as Argentum knows them.
2. `file`: a file of the project, such as a test report in JSON.
3. `command`: a program with its arguments. The widget waits until the person allows it.
4. `page`: an address. It waits too, needs the Web pages module, and contacts a server each
   time.

Run the command or read the file once yourself and look at the output. Build only on fields
that you saw. Prefer output in JSON, and a command that ends in a few seconds and changes
nothing. Never put a key into a command or an address.

## 3. What it shows

- The answer comes first, as a `value` or a `progress`. The details come below it, five lines
  at most.
- The title names the thing, not what to do with it: "Pull requests", not "To review". It
  often stands right beside the rows of Argentum itself.
- Every number has a name and a unit: "Failed tests: 3", "Build time: 42 s". A label with a
  small first letter is read after its number: "2 waiting for review".
- `list` for names, `table` for two or three facts each, `chart` only for a change over time.
- Leave out what is always the same.
- Think of the good day: "Failed tests: 0" is an answer, an empty card is not.
- One `button` at most, with a message the person would send next, such as "Fix the failed
  tests". It fills the message box and sends nothing.

## 4. Where and how often

- `sidebar` for what is always of interest, `above-message` for the work of this chat,
  `status-bar` for one number, `new-chat` for the start of a day, `side-panel` for more than
  a few lines.
- With `after_reply` it is read again when a run ends. That is enough for most. Use `every`
  only for what changes by itself, and not more often than someone would look.

## 5. Check

Read it again with `show`. If values are missing, compare the names with the real output. Then
say in one sentence what the widget shows, and what it waits for.
