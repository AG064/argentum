# Windows computer use

Computer use lets the agent read and operate Windows applications through UI
Automation, the accessibility interface Windows provides. It works in three ways:

- **Agent tools.** The agent looks at the windows you have open and carries out
  steps in them with `desktop_look` and `desktop_run`.
- **Direct commands.** You run `argentum desktop ...` yourself.
- **Reviewed application.** The agent operates one application that Argentum
  launches from a configuration you reviewed, with the tools of the desktop
  extension.

Computer use is not a sandbox. It works through the controls applications
expose wherever there are any, because that is fastest and most exact. Only for
what an application draws itself does it read a picture and click a place.

## Where it is available

It is part of the desktop app and the `argentum` CLI on Windows, and it is off.
Turn on **Windows desktop control** in the capabilities to let the agent use it.
The direct commands work without that switch, because you run them yourself. The
reviewed application adapter is in the `argentum-genesis-desktop-control`
download.

`argentum desktop status --json` shows whether the build includes it, the
capability state and the registered tools. It lists no windows and sends no input.

## Agent tools

`desktop_look` lists the windows that can be used. With a window, it reads the
controls that window shows, one line each, such as `button "Save"` or
`edit "Name" = "Ada"`.

`desktop_run` carries out up to 32 steps in one application in a single call:

| Step | What it does |
| --- | --- |
| `press` | Activates a control, as a click does |
| `click` | Clicks a control, drawn text or a point such as `120,340`, counted from the corner of the window |
| `set` | Replaces the text of a field |
| `check` | Turns a check box or switch `on` or `off`, or chooses a radio button with `on` |
| `expand`, `collapse` | Opens or closes a menu, list or tree branch |
| `scroll` | Scrolls a control `up`, `down`, `left` or `right` by a page |
| `wait` | Waits until a control is there |
| `keys` | Presses key chords, such as `Ctrl+S`, in the window in front |
| `type` | Types text as keys in the window in front |

A step names its control the way `desktop_look` shows it. The control may belong
to a dialog that only opens after an earlier step, so a whole dialog can be one
call. Each step waits up to 4 seconds for its control, and no longer than needed.
The run stops at the first step that cannot be done, when a name fits more than
one control, or after 30 seconds. The result lists what changed in the window.
When no control of the named kind appears and exactly one usable control has that name,
the step uses that one.

It is fast because it reads a window with one request instead of one for each
control, waits for Windows to report a change instead of for a fixed time, and
needs fewer answers from the model.

Each step checks the live control again before it acts, and stays inside the
windows of that one application.

### What you see while it works

The window in use has an outline with the label "Argentum is using this window",
and a ring shows for a moment on the control in use. A cursor of its own goes to each
control in about a tenth of a second and says the step, such as "Pressing Save
(2 of 5)". The words stand under or over the control and not on it. Between calls it says
that the model is thinking. It never shows text that is typed, no step waits for it, and
your own mouse does not move for it. All of it has the accent color of your theme, with a
thin dark or light rim where that color alone would be hard to see, and speaks the
language of the app. The outline lies around the
window, not over it. Clicks go through all of it, it never takes the focus, and it
stays right above its window, so other windows cover it as usual. It goes when the run
ends, or 30 seconds after the last use.

### Applications that draw their own contents

Games, canvases and some toolkits tell Windows about no controls. When most of a
window is such a blank area, Argentum takes a picture of the window, also when it is
behind others, and reads the text with the recognizer that is part of Windows. The
view then has lines such as `drawn "New game" at 397,251`. `press` and `click` work on
them by name. This needs no model that can see pictures, and it takes about a fifth of
a second.

- The picture is read on your computer. It is not saved and not sent. The text is.
- A window with a password field is not captured.
- Only text is found, not icons or shapes. A click on a point can reach those.
- It needs a Windows language pack with text recognition for your language, which
  most installations have.

A click is sent to the window as a message, so your pointer does not move and the
window can stay behind others. When the window is already in front, it is a real
click, because some programs take nothing else. The pointer then goes back to where
it was. Some programs ignore clicks sent to them while they are behind other
windows, and the result then says that nothing changed.

## Direct commands

You run these yourself at a terminal.

```powershell
argentum desktop look [--window TITLE_OR_HANDLE] [--json]
argentum desktop run --window TITLE_OR_HANDLE --steps FILE_OR_JSON --confirm TITLE_OR_HANDLE [--dry-run] [--json]
argentum desktop list [--json]
argentum desktop inspect --hwnd 0x... [--depth N] [--json]
argentum desktop screenshot --hwnd 0x... --output C:\path\window.png [--json]
argentum desktop invoke --hwnd 0x... --element <selector> --confirm <HWND> [--dry-run] [--json]
argentum desktop type --hwnd 0x... --element <selector> --text TEXT [--mode value|keys] --confirm <HWND> [--dry-run] [--json]
argentum desktop keys --hwnd 0x... --element <selector> --chord CHORD [--chord CHORD ...] --confirm <HWND> [--dry-run] [--json]
```

- `look` and `run` do what the agent tools above do. `--steps` takes a JSON list or
  a file with one, for example
  `[{"do":"set","on":"Name","text":"Ada"},{"do":"press","on":"Save"}]`. `--confirm`
  repeats the window. `--dry-run` checks the steps and prints them, and touches no
  window.
- `list` shows up to 64 top-level windows with handle, process, title, class and
  position.
- `inspect` prints the control tree of one window: name, type, automation id,
  class, position and flags such as enabled, focused, offscreen and password.
  It reads at most 8 levels and 256 elements, and never reads control values.
- `screenshot` saves a PNG of one window. It never captures the whole desktop.
  The image is limited to 8 megapixels and 32 KiB.
- `invoke` activates a control with UI Automation Invoke or SelectionItem. It
  does not click a coordinate or move the pointer.
- `type --mode value` (the default) writes to a writable text control. It rejects
  read-only controls. `--mode keys` sends keystrokes to a control that already
  has focus in a window that is already in the foreground.
- `keys` sends key chords (such as `Ctrl+S`) to a focused control in a foreground
  window. At most 8 chords per command.
- `--confirm` takes the same window handle as `--hwnd`. It is required for
  `invoke`, `type` and `keys`.
- `--dry-run` finds and checks the window and control, then prints the action it
  would take, without performing it. `--confirm` is still required. JSON output
  then has `dry_run: true` and `applied: false`.

Text is limited to 1,024 characters, with newline and tab as the only control
characters. Element references are only valid for the window state you just inspected.

Before each `invoke`, `type` and `keys` Argentum looks the window and control up again and checks that
nothing changed (title, class, position, process, control name, type and
position). It fails if any of those differ.

A successful command means Windows accepted the request, not that the application
did what you wanted. Inspect again after every action.

## Reviewed application tools

These tools drive one application at a time, and only one that Argentum
launched itself from a configuration you reviewed. They cannot attach to
applications that are already running or look through your windows.

- `desktop_launch` starts the configured application with one document from a
  list you approved. The model picks a document name from that list, not a path.
- `desktop_observe` returns the application's controls, with references, and the
  document text. The text is untrusted. Results come in pages (follow
  `next_offset`). Every new observation makes earlier references invalid.
- `desktop_action` acts on one observed control: invoke, expand or collapse,
  select, toggle, set a value, select or search text, or scroll. For editors that
  expose no text interface, you can separately enable typing at the current
  selection (at most 256 characters; newline and tab only) and a short fixed list
  of standard menu commands (File/Open, File/Save As, Edit/Select All,
  Search/Find, Search/Find Next). Both are off by default.
- `desktop_screenshot` captures the application window. Password surfaces are not
  captured.
- `desktop_close` closes the application Argentum launched and nothing else.

To use them, install, configure and activate the desktop adapter as an
[extension](EXTENSIONS_BROWSER.md) (the `extensions/windows-desktop` folder in the
download). Configuration pins the application, the adapter and its documents by
SHA-256 and sets an action limit between 1 and 1,536 for the campaign. Changing
the configuration removes the activation.

Argentum shows a small status window with Stop and Resume controls. If it sees
real keyboard or mouse input from you, or another window takes the foreground, it
pauses until you resume. Nothing is retried automatically after an action whose
result is unknown.

## Approval

Turning computer use or another capability on or off keeps Full Access, and choosing
Full Access or Developer keeps the modules you had turned on.

The first use in a workspace asks, except in the profiles that never ask. That
approval says what computer use can read and do. Nothing is read before you
answer, and approvals from versions before 0.1.9 do not count as an answer.

After that:

| | Looking at windows | Pressing, clicking and typing |
| --- | --- | --- |
| Read only | Not available | Not available |
| Profiles that ask | Allowed | Asks, as a command does |
| Full Access, Developer, or a Custom set you made | Allowed, also the first time | Allowed, also the first time |

You can approve one call, the run or the session, as with other tools. An
approval shows every step, with secrets masked. Turning the capability off stops
computer use at once. Model output, window text and document content cannot grant
approval.

### Answering without leaving the application

When a run asks, a small panel also shows beside the application. It lists every step
and offers **Allow once**, **Allow in this run** and **Deny**. It never takes the
focus, so open menus stay open and the next steps can use the keyboard. The panel shows
in the app and in the terminal chat. The same question waits in Argentum, and the first
answer counts.

- The first use in a workspace is answered in Argentum, because it has a notice to read.
- When the steps do not fit, the panel only offers **Deny**. Read and allow them
  in Argentum.
- Only a real mouse, pen or touch counts, not a click made by a program. Over remote
  desktop software that makes clicks itself, answer in Argentum.
- When you approve in Argentum, the application you came from goes back in front.

The reviewed application tools ask as extensions do.

## Limits

| Limit | Value |
| --- | --- |
| Windows listed | 64 |
| Steps in one run | 32, at most 30 seconds |
| Controls read by `look` and `run` | 2,000, of which 300 lines or 24 KiB are shown |
| Control tree of `inspect` | 8 levels, 256 elements, 64 KiB |
| Text per command | 1,024 characters |
| Key chords per command | 8, each up to 32 characters |
| Screenshot | 8 megapixels in, 32 KiB PNG out |
| Picture for drawn text | 8 megapixels, at most 300 pieces of text |
| Text per `replace_selection` action | 256 characters |
| Model tool actions per campaign | 1 to 1,536, set in the configuration |

## Keys that are blocked

Key input allows Ctrl, Shift and Alt combined with letters, digits,
navigation and editing keys, and F1 to F12. These are rejected:

- the Windows key, Alt+Tab, Alt+Esc, Alt+F4, Ctrl+Esc and Ctrl+Shift+Esc
- Ctrl+Alt+Delete
- the clipboard shortcuts Ctrl+C, Ctrl+X, Ctrl+V and Shift+Delete
- bare modifier keys and arbitrary key codes

## Not supported

- **Dragging, right clicks and double clicks.** A step clicks once with the left
  button. The window under the point is checked right before the click, and a click
  never goes to another application.
- **Focus stealing.** Key input goes only to a window that is already in the
  foreground, and Argentum never brings a window forward.
- **Password fields.** They are rejected for actions and screenshots, and
  their values are never read. Applications that do not tell Windows a field is a
  password cannot be detected.
- **Programs that could widen access.** Argentum's own windows, terminals, password
  managers, the registry editor, Task Manager and Windows settings are refused.
  Other applications can still contain a terminal, such as a code editor.
- `inspect` does not read control values; `look` and `run` read the text of fields
  that are not passwords. There is no clipboard access, shell, general
  file access or whole-desktop capture.
- Elevated applications are refused unless Argentum is also elevated. Windows in
  another session, on the secure desktop (such as the UAC prompt), minimized,
  hidden or not responding are refused.

An application can still do anything your Windows account can do in response to a
click or keystroke, including network access. Computer use is not an operating
system sandbox.

## Privacy

Window titles, control names, document text and screenshots can contain private
information. What the agent reads, and screenshots of a reviewed application, are
sent to your model provider. Do not share or commit them. Image input works only on the
ChatGPT route. Pictures taken to read drawn text are not sent.

## Limitations

Computer use is tested with automated checks. It has not been validated across
many different desktops, display scaling (DPI) settings and multi-monitor setups,
and applications differ in how well they support UI Automation.
