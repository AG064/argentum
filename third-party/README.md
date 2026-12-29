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

## pokka-core 1.0.5 (reduced and patched)

Folder: `pokka-core/`

- Upstream: `rust/pokka-core` in `pokka_tts-1.0.5.tar.gz` from https://github.com/bgub/pokka/releases,
  SHA-256 `e0c0e72405ad390fb31863e6bbd500bcbe69b534db9b46ffb8c22f1a4bd5296a`. It is not on
  crates.io, so the copy here is the only source. The exception is written down in `SECURITY.md`.
- License: Apache-2.0 (`LICENSE`). `LICENSE-READINGS.txt` has the MIT and BSD-2-Clause terms of the
  pronunciation tables in `data/`, and `LICENSE-ASSETS.md` those of the word lists that come with
  the model.
- What it does: turns text into speech with a model that the owner downloads. `argentum-speech` is
  its only user, on Windows.
- Updates: only by hand, after the same review. Neither Cargo nor Dependabot changes it.

Left out of the copy: the CUDA and Metal engines, the encoder that copies a voice from a recording,
the browser build and the scripts that made `data/`.

Changes:

1. Ported from wgpu 24 to wgpu 30, the version Argentum already uses.
2. `safetensors.rs` checks the header length against the size of the file before it reads the header.
3. `Cargo.toml`: not published, no browser target, fewer wgpu features and a workspace of its own.
4. `LICENSES.md` and `READINGS-LICENSES.txt` are named as above, so the package script finds them.
5. Formatted with this workspace's rustfmt settings.

Review of 2026-12-24: the copy opens no network connection, starts no process and writes no file. It
reads files only from the folder it is given, and one environment variable, `RAYON_NUM_THREADS`.
Unsafe code is limited to SIMD instructions, the thread pool and reading tensors.

## gpui_renderer_d3d11 0.3.0 (patched)

Folder: `gpui_renderer_d3d11/`

- Upstream: crates.io `gpui_renderer_d3d11` 0.3.0, checksum
  `45d177a9bb51b2ce8ec40209b89bee463d9571e4cb6844546ee8455512e07447`. It is the part of
  GPUI that draws a window with Direct3D 11.
- License: Apache-2.0, copyright 2022 - 2025 Zed Industries, Inc. `LICENSE-APACHE` is
  unchanged.
- Wired in through `[patch.crates-io]` in `crates/argentum-desktop/Cargo.toml`. Only the
  desktop window uses it, and only on Windows.
- Left out of the copy: `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.lock` and
  `Cargo.toml.orig`.

To see the exact change, run from the repo root:

```powershell
diff -ru --strip-trailing-cr <registry copy of gpui_renderer_d3d11-0.3.0> third-party/gpui_renderer_d3d11
```

### What changed, and why

GPUI cannot blur what is behind an element, and every glass theme needs that. Changes are
marked `Added by Argentum` or `Changed by Argentum`:

1. `src/glass.rs` (new) and a section at the end of `src/shaders.hlsl`: before a pane is
   drawn, the part of the window under it is copied, made smaller four times and larger
   again, and then drawn back blurred, bent at the edge and tinted.
2. `src/directx_renderer.rs`: finds the panes among the quads and draws them in order.
3. `build.rs` and `src/gpui_renderer_d3d11.rs`: compile the new shaders.
4. Large, soft shadows are dithered, so they show no steps on dark colors.

A pane is an ordinary quad with a gradient whose angle is turned by more than 7200 degrees.
A renderer without this change draws the same quad as a translucent gradient, so nothing
breaks on other systems or if the copy is dropped. The code reads the copied window only on
the graphics card. It opens no files and no network connections.

### When to drop this copy

When GPUI can blur behind an element itself. A new GPUI version needs the same four changes
carried over by hand, because the versions have to match.

## Theme colors

The themes below use the color values their makers published. No code or files were copied.
The values are in `crates/argentum-domain/src/ui/presets.rs`. Shades a
palette does not name, such as hover and lines, are ours, and some quiet text was moved a
little so that it keeps the contrast Argentum asks for.

| Theme | Made by | Source | License |
| --- | --- | --- | --- |
| Catppuccin Mocha, Latte | Catppuccin | https://github.com/catppuccin/catppuccin | MIT |
| Tokyo Night | Enkia | https://github.com/enkia/tokyo-night-vscode-theme | MIT |
| Dracula | Dracula Theme | https://github.com/dracula/dracula-theme | MIT |
| Nord | Sven Greb | https://github.com/nordtheme/nord | MIT |
| One Dark | GitHub | https://github.com/atom/atom/tree/master/packages/one-dark-ui | MIT |
| Gruvbox | Pavel Pertsev | https://github.com/morhetz/gruvbox | MIT |
| Rosé Pine, Rosé Pine Dawn | Rosé Pine | https://github.com/rose-pine/rose-pine-theme | MIT |
| Everforest | Sainnhe Park | https://github.com/sainnhe/everforest | MIT |
| Kanagawa | Tommaso Laurenzi | https://github.com/rebelot/kanagawa.nvim | MIT |
| Solarized Dark, Light | Ethan Schoonover | https://github.com/altercation/solarized | MIT |
| GitHub Light | GitHub | https://github.com/primer/github-vscode-theme | MIT |
