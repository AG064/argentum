# Widgets

A widget is a small card that the agent makes for you: test results, a build, open issues,
a checklist for a release. You describe it, and it stays where you can see it.

## Make one

1. Turn on **Widgets** in the **Marketplace**.
2. Ask for one in a chat: "Make a widget that shows which tests fail, in the sidebar".
3. If it runs a command or reads a web page, it waits with exactly that command or address
   until you press **Always allow**.

![Widgets in the sidebar and above the message box](images/widgets.webp)

## Put it where you want it

Carry a widget by its title. Dashed outlines show the six places: the sidebar, above the
message box, the side panel, the status bar, the new chat page, and over the window. The
menu of a widget does the same with **Move to**, and also refreshes it, shows it in every
project, or removes it.

Above the message box a widget is one line: the sign for widgets, its title, and the first
number, such as "Pull requests, 2 waiting for review". A click opens the rest.

**Settings > Appearance > Widgets** lists all of them.

## What it can do

It shows text, numbers, lists, tables, checklists and charts from a file of the project, a
command, a web page, or Argentum itself, such as the tokens you used. A button in a widget
puts text into your message box or opens a file or a page. It never sends a message by
itself, runs a command or changes a setting.

Widgets that you write yourself are described in
[Interface modules](https://github.com/AG064/argentum/blob/development/docs/UI_MODULES.md#widgets).
