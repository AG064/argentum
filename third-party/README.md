# Vendored third-party code

## i-slint-backend-winit 1.19.1 (patched)

Folder: `i-slint-backend-winit/`

- Upstream: crates.io `i-slint-backend-winit` 1.19.1, registry source
  `registry+https://github.com/rust-lang/crates.io-index`, checksum
  `2d170c0918bd38f3afd3dcced2056f8741b8652867ab2554d58a47ad870eab09` (from `Cargo.lock`).
- Upstream license: `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`.
  Argentum uses the `GPL-3.0-only` option. The `LICENSES/` folder and file headers are unchanged.
- Wired in through `[patch.crates-io]` in the workspace `Cargo.toml`.
- Left out of the copy, because they are cargo or registry metadata: `.cargo-ok`,
  `.cargo_vcs_info.json`, `Cargo.lock` and `Cargo.toml.orig`. `Cargo.toml` is the registry
  file as published.

To see the exact change, run from the repo root:

```powershell
diff -ru --strip-trailing-cr <registry copy of i-slint-backend-winit-1.19.1> third-party/i-slint-backend-winit
```

The patch touches `renderer/sw.rs` (about 76 changed lines, mostly the re-indented render block),
`winitwindowadapter.rs` (two hooks), `lib.rs` (one module line) and the new `redraw_log.rs`. Nothing
else in the copy differs. Upstream formatting is kept: the files are rustfmt-clean with
`use_small_heuristics = "Max"`, which is the setting that matches the upstream copy. The
workspace `cargo fmt --all` run does not format this folder, because it is not a workspace member.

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
3. `lib.rs`: declares the new `redraw_log` module, and a new `invalidate_all` renderer hook.
4. Alt-tab repaint (issue #103): the first fix only helped when nothing at all was dirty. After
   alt-tab a small part of the UI is usually dirty (a cursor, a clock), so only that part was
   redrawn and the rest stayed stale until Settings changed the whole window. Now a redraw that
   the operating system asked for (Slint had not armed `pending_redraw`) and a focus gain both
   call `invalidate_all`, which makes the next software frame a full repaint. `occluded` uses the
   same flag, because `render()` used to overwrite the repaint mode it set on every frame.

### Port to 1.19.1

The same four changes were carried from 1.18.1 to 1.19.1. In 1.19.1 the focus handler moved, so
the alt-tab repaint is placed before `activation_changed` in the new `Focused` arm by hand. The
1.19.1 notes list repaint fixes (text not repainting with partial rendering, every change rendered
twice on Windows and X11), but not this bug, so the patch stays.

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
