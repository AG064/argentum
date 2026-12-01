# Vendored third-party code

## i-slint-backend-winit 1.18.1 (patched)

Folder: `i-slint-backend-winit/`

A copy of the `i-slint-backend-winit` crate from the crates.io release 1.18.1, which Slint
publishes under `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`.
Argentum uses the `GPL-3.0-only` option. The copy is wired in through `[patch.crates-io]` in the
workspace `Cargo.toml`. The license texts and the file headers are unchanged.

### What changed, and why

Issue AG064/argentum#42: on Windows, the main UI can turn transparent and stay that way until
something else redraws the whole window. The winit software renderer repaints only the dirty
parts of the window, and it reuses the previous buffer when the buffer age allows it. When
Windows asks for a repaint (after `WM_PAINT`, or after a DWM or display event), winit delivers
`RedrawRequested` but Slint has nothing dirty, so nothing is presented and the window keeps the
stale or blank pixels.

Changes, all marked `Argentum change` or `Added by Argentum` in the source:

1. `renderer/sw.rs`: when a frame has no dirty region, the software renderer repaints the whole
   window once with a new buffer, then presents it. This runs only on frames that would otherwise
   present nothing, so normal partial redraws are unchanged.
2. `redraw_log.rs` (new file) and the hooks in `winitwindowadapter.rs` and `renderer/sw.rs`:
   opt-in local logging. The log is written only when the environment variable
   `SLINT_SW_REDRAW_LOG` names a file. It counts `RedrawRequested` events, rendered frames,
   presented frames and forced full repaints. Nothing is sent anywhere.
3. `lib.rs`: declares the new `redraw_log` module.

### Status

- The change is not verified on a Windows desktop. Only the build and the existing tests were run.
- The upstream bug report text is in `slint-issue-42.md` in this folder. The owner decides
  whether to post it. Nothing has been posted.

### When to drop this copy

Remove the `[patch.crates-io]` entry and this folder when a Slint release that contains the
upstream fix is pinned in `Cargo.toml`. Check the fix against the logging in step 2 before
dropping it.

### Licenses and notices

The `LICENSES/` folder and the file headers are kept as they came from upstream. `REUSE.toml`
annotates this folder with the upstream license expression.
