# Draft upstream report: winit software renderer keeps stale pixels after an OS-requested redraw (Windows)

Status: draft for the owner. Not posted anywhere.

## Summary

On Windows, with the winit software renderer (`SLINT_BACKEND=winit-software`), a window can
turn blank or transparent after the OS asks it to repaint, and it stays that way until some
part of the UI changes. Only the parts that keep changing (for example a text input) keep
drawing.

## Where it comes from (source reading, 1.18.1)

- `i-slint-backend-winit/renderer/sw.rs`, `render()`: the repaint mode is set from
  `softbuffer` buffer age. Age 1 selects `RepaintBufferType::ReusedBuffer`, so only the dirty
  items are drawn into the buffer.
- `softbuffer` 0.4.8 on Win32 returns age 1 once a buffer has been presented, and it keeps the
  pixels in its DIB section. `present_with_damage` copies only the damaged rectangles to the
  window DC.
- winit 0.30 handles `WM_PAINT` with `ValidateRect` and sends `RedrawRequested`.
- `draw()` then renders with an empty dirty region. Nothing is presented, so the area that
  Windows dropped is validated but never refilled.
- The only full-repaint path is `occluded(true)` or a resize, which reset the mode to
  `NewBuffer`. A partial invalidation from Windows does not reach either path.

## Reproduction

Not reproduced on hardware yet. Reported on Windows 0.1.0 of Argentum (Slint 1.18.1, software
renderer). The UI goes blank except for a text input, and a full-window change brings it back.

## Suggested fix

When a frame has no dirty region, render the whole window once with
`RepaintBufferType::NewBuffer` and present that. This affects only frames that would otherwise
present nothing. A patched copy with this change is in Argentum's `third-party/` folder.

## Environment

- Slint 1.18.1, winit 0.30.13, softbuffer 0.4.8
- Windows 11 (build 26100), software renderer
