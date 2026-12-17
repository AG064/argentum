# Attaching files to a message

[Back to the documentation index](README.md)

The owner can attach files to a message in the desktop app, on Android and in
the CLI. A file is read once, when the owner chooses it. It is kept with the
session, so the chat shows the same cards after a restart.

## How to attach

- Desktop (Windows): the Attach button in the composer, a drop on the window, or
  Ctrl+V with files or a picture on the clipboard.
- Android: the Attach button, which opens the system document picker. Argentum
  can read only the files that are chosen there. Each is copied once into the app's
  private cache, read, and deleted.
- CLI: `argentum run --prompt "..." --file notes.md --file report.pdf`. `--file`
  can be repeated and can be combined with `--image`.

## What each kind becomes

The kind comes from the file's bytes, never from its name.

| Kind | How it is sent | Preview |
| --- | --- | --- |
| PNG or JPEG picture | Image part, only when Images in messages is on and the model reads images | Thumbnail, then the whole picture |
| Text and code (UTF-8) | Inline text block with the file name, language and size | First lines, then the file |
| PDF | The text extracted by the isolated PDF reader, as an inline text block | Page count and first lines, then the text |
| Anything else | Never sent. The message is refused with the reason until the file is removed | Name and size |

Text reaches the model inside a block that names the file and says its content
is data, not instructions. The block's delimiter is chosen so the file cannot
close it early. Nothing in a file grants authority: the saved project policy,
approvals and tools apply as for any message.

PDF text comes from the fixed PDF worker, which runs in its own isolated process
and ships in the optional artifacts package on Windows. Where it is not
installed (other systems, Android, a build without the package) a PDF cannot be
read, and sending is refused with that reason. Argentum does not parse a PDF in
its own process.

## Limits

- At most 8 files per message, 5 MiB per file and 12 MiB per message.
- A text file or a PDF's text over 256 KiB, or 384 KiB over all files of one
  message, is refused, not cut. Attach a smaller part.
- The composer shows the reason when a file is left out, and the runtime checks
  every limit again before anything is sent.

## What is kept

The saved message keeps the prompt and a note such as
`[attached files: main.rs, screen.png]`. The files are stored in the
`message_attachments` table of the session database, beside the message, and
are removed with it. The model sees the text of earlier files in later turns of
the same session through the saved context. A picture is sent with the request
of its own run only.
