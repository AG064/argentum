# Attaching files to a message

[Back to the documentation index](README.md)

The owner can attach files to a message in the desktop app, on Android and in
the CLI. A file is read once, when the owner chooses it. It is kept with the
session, so the chat shows the same cards after a restart.

## How to attach

- Desktop: the Attach button in the composer (Windows and Android), a drop on the
  window, or Ctrl+V (Cmd+V on a Mac) with files or a picture on the clipboard, on
  Windows, macOS and Linux. A card appears in the composer at once, with a spinner
  and a remove button, while the file is read and a picture is prepared. A message
  waits until its cards are ready. If a file cannot be used, the card shows why.
- Android: the Attach button, which opens the system document picker. Argentum
  can read only the files that are chosen there. Each is copied once into the app's
  private cache, read, and deleted.
- CLI: `argentum run --prompt "..." --file notes.md --file report.pdf`. `--file`
  can be repeated and can be combined with `--image`.
- Terminal chat: Ctrl+V or Alt+V with files or a picture copied, a file dragged into
  the terminal, or `/attach PATH...`. See Terminal chat below.

## Pasting

| Where | Keys | What is read |
| --- | --- | --- |
| Windows desktop app | Ctrl+V | Copied files, then a copied picture (the PNG format that browsers and the Snipping Tool use, which keeps transparency, then a bitmap) |
| macOS and Linux desktop app | Ctrl+V or Cmd+V | Copied files, then a copied picture |
| Terminal chat | Ctrl+V or Alt+V | The same, on Windows, macOS and Linux. Alt+V is the key for Windows Terminal and WSL, which take Ctrl+V for themselves |
| WSL | Alt+V | When the Linux clipboard has nothing, Windows PowerShell is asked for the picture. The command is fixed text, runs only when you press the key, and is stopped after 6 seconds or 48 MB of output |

When the clipboard holds neither a file nor a picture, the key pastes its text as
usual. Nothing is ever written to the clipboard. With no display (a plain SSH
session) there is no clipboard to read, and terminal paste is the only way.

In the terminal, a paste or a drag whose whole text is one or more existing
pictures becomes attachments instead of text: plain paths, paths in quotes (Windows
"Copy as path"), `file://` links with percent-encoding, and paths with
backslash-escaped spaces (a macOS drag), separated by spaces or line breaks. The
bytes decide, not the name, so a HEIC picture is attached as a refused card with its
reason. Any other file is never attached by a paste, because the path may have
been pasted only to ask about it (for example a `.env` or an SSH config): the text
is inserted as typed and the status line says to press Enter to send the path
as text, or to use `/attach PATH` to attach the file. `/attach` and the file list
on the clipboard (Ctrl+V or Alt+V after copying files in a file manager) attach
any file, because they are explicit. A relative path is taken from the workspace folder.

## Pictures

PNG, JPEG, GIF (first frame), WebP and BMP are read, whatever the file is named.
Before a picture is sent it is checked, turned upright (JPEG and other EXIF
orientation, so a phone photo is not sideways), shrunk so its long edge is at
most 2000 px, and saved again if needed:

- A PNG or JPEG that is upright, at most 2000 px and under 3.75 MiB is sent as it
  is, byte for byte.
- Otherwise the picture is saved as PNG when it has transparency, is small, or
  looks like a screenshot, and as JPEG (quality 85) when it is a photo. If the result
  is over 3.75 MiB the quality, then the size, is lowered until it fits. The limit
  leaves room for base64, which makes the data a third larger, under the 5 MiB of
  the strictest provider.
- The name's extension follows the new format: `screenshot.bmp` becomes
  `screenshot.png`.
- A picture file can be up to 40 MiB on disk, because it is made smaller. Any other
  file keeps the 5 MiB limit. A picture of more than 100 million pixels is refused
  without being decoded, so a crafted file cannot use up memory.
- HEIC, HEIF, AVIF and TIFF are refused with a reason, such as "HEIC pictures are not
  supported yet. Save it as JPEG or PNG."

This work runs in the background, so the interface stays responsive. The runtime
still accepts only PNG and JPEG and checks every limit again.

## Text encodings

UTF-8 text is read as it is, and a UTF-8 byte order mark is removed. UTF-16 text
with a byte order mark, which many Windows editors and tools write, is converted to
UTF-8 when it is attached, so it is read as text and not refused.

## Terminal chat

- `/attach PATH...` attaches files. `/detach` removes all pending files and
  `/detach N` removes number N.
- Pending files show as chips above the composer, for example
  `[Image #1 screenshot.png 340 KB] [File #2 main.rs 2 KB]`. A chip shows `preparing`
  until its file is ready, and Backspace on an empty composer removes the last chip.
  A file that is left out is named in the status line with the reason.
- Enter sends the message with its files. They are cleared only when the message is
  handed on. A message that waits for a file still being prepared, a run that is
  still working, local text-only chat and `/steer` all refuse with a reason and keep
  the chips and the draft. A message with files and no text is sent with a short
  default request, because a request needs some text.
- The limits are the same as in the desktop app.

## What each kind becomes

The kind comes from the file's bytes, never from its name.

| Kind | How it is sent | Preview |
| --- | --- | --- |
| Picture (PNG, JPEG, GIF, WebP or BMP, sent as PNG or JPEG) | Image part, only when Images in messages is on and the model reads images | Thumbnail, then the whole picture |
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

- At most 8 files per message, 5 MiB per file (40 MiB on disk for a picture, which is
  shrunk first) and 12 MiB per message.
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
