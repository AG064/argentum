# Vendored third-party code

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
