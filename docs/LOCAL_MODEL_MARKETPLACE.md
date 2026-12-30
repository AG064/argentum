<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->
# Model marketplace

Status: on the development branch for Windows desktop, not released. The
interface is a minimal first version. The interface revamp is planned for 0.2.0.

Settings > Providers has a "Model marketplace (Hugging Face)" section under the
local model add-on. It finds GGUF models on Hugging Face and downloads one into
the same model folder the add-on uses, `<data>/models/`. Any GGUF there can be
chosen as the llama.cpp model, and starting it asks for approval as before.

## What you see

1. Type a search and press Search. Argentum asks the public Hugging Face API for
   GGUF repositories matching it, most downloaded first, and shows downloads,
   likes, license and whether the model is gated.
2. Open a repository to see its GGUF files: each quantization with its size and
   file names, split models as one entry with their parts, and vision
   projectors (`mmproj`) separately. The repository line shows license, context
   length, parameter count, architecture and the commit the files come from.
3. Review a file to see exactly what would be downloaded: each file's path and
   size, the SHA-256 it is checked against, the license, the disk space it
   needs against the free space on the drive, and the folder it goes to. If the
   drive does not have the space plus 1 GiB, Download stays disabled.
4. Download fetches the files. Cancel stops it and keeps what was downloaded,
   so downloading again resumes. "Discard partial download" deletes it.

## Checks

- Every file is pinned to the commit that was listed, so a repository change
  during a download cannot swap the file.
- Each file is checked against the SHA-256 that Hugging Face publishes for it,
  its Git LFS object id, and its exact size. A file that does not match is
  deleted. Files with no published SHA-256 are not offered.
- A partial download is kept as `<file>.download` with a small record of the
  repository, commit, path, size and SHA-256. It is resumed with an HTTP range
  request only if that record matches. If the server ignores the range, the
  file starts over.
- Repository names and file names are checked strictly. A path that could
  leave the model folder is not offered.
- Model files have no publisher signature. The checksum proves the file is the
  one Hugging Face lists, not who made it. Read the model card and license.

## Recommended for your hardware

Argentum reads this computer's installed memory and its GPUs from Windows
(`GlobalMemoryStatusEx` and DXGI adapter descriptions) when Settings opens. The
values are shown at the top of the marketplace, used only for the marks below,
and never sent, stored or logged. The GPU with the most dedicated memory is the
one counted.

Each quantization gets one of these marks, using the launcher's own rules
(`crates/argentum-providers/src/local_fit.rs`):

| Mark | Rule |
| --- | --- |
| Fits fully on GPU | File size plus the estimated KV cache fits in GPU memory minus the `--fit-target` margin the launcher uses: 1,024 MiB (llama.cpp's default), or 2,048 MiB with a vision projector. |
| Fits with offload to system memory | It does not fit on the GPU, and the rest fits in system memory minus 4 GiB for Windows and other programs, and under the Job Object memory limit the launcher sets for that model. |
| Runs on the CPU | No GPU was found and it fits in system memory as above. |
| Will not fit | Neither, or the file is over the launcher's 256 GiB model limit. |

The KV cache depends on the model's architecture, which the Hub does not list,
so it is estimated: 128 KiB per context token for a model of about 4.5 GB,
scaled with file size between a quarter and four times that, at the launcher's
default context of 8,192 tokens. Mixture-of-experts models often need less than
the estimate. llama.cpp still measures free memory at each launch and places
what fits.

The largest quantization that fits fully on the GPU is marked "recommended for
this computer". If none does, the largest that runs with offload or on the CPU
is marked instead.

## Reported speeds

The Hugging Face Hub publishes no speed field for models, so there is no public
metadata to show. Speeds come from one file the project controls:
`community/local-model-speeds.json`, where every entry arrives by a reviewed
pull request (see `community/README.md`). Each quantization shows the fastest
reported speed with its GPU and RAM, or "No reported speed yet".

A copy of the table is built into the app, so showing speeds sends nothing.
"Refresh speeds" fetches the current file from
`raw.githubusercontent.com/AG064/argentum/development/...`, only when pressed.
The app refuses a table with unknown fields or implausible values.

### Sharing your own speed

Nothing is measured or shared unless you press a button, and Argentum never
sends a report itself.

1. Start a local model as usual and approve it.
2. Press "Measure speed". Argentum sends one fixed prompt to that running model
   on 127.0.0.1, asks for up to 128 tokens, and times the generation from the
   first token to the end.
3. Argentum shows the result and, if you choose to share it, the whole report:
   repository, quantization, GPU model, RAM size in GB and tokens per second.
   Nothing else is in it. The repository is known for files downloaded from the
   marketplace (recorded in `<data>/models/marketplace-sources.json`) and for
   the add-on's models. For any other file no report is offered.
   In the 0.2.0 window this is on the row of the running model under Settings >
   Models > This computer, and "Share" shows the report. In the terminal it is in the
   list of models in `argentum chat`.
4. "Open report on GitHub" opens a prefilled new issue on the Argentum
   repository in your browser. You submit it there, or close the tab. "Close"
   discards the report.



Public models need no account. A gated model needs a Hugging Face token and
its terms accepted on huggingface.co. "Set Hugging Face token" opens the
Windows credential prompt, and the token is kept in the Windows Credential
Manager under `marketplace/huggingface-token`. It is never shown, logged or
placed in the interface's text. It is sent only to huggingface.co. When a
download redirects to Hugging Face's storage host, the token is not sent
there. "Remove Hugging Face token" deletes it.

## Network use

Requests go to huggingface.co (and the storage host a download redirects to)
only when you press Search, Open or Download. Nothing about your computer is
sent. See the no telemetry rule in `SECURITY.md`.

## Limits

- A split model's later parts also appear as files in the llama.cpp model
  list. Pick the first part.
- A downloaded `mmproj` file is not added to the model's `.adapters` list
  automatically. Add an `mmproj <file>` line as described in
  `docs/LOCAL_MODEL_ADDON.md`.
- The code is in `crates/argentum-update/src/hub.rs` (client and download) and
  `crates/argentum-view/src/market/` (what the Marketplace shows). The window draws it in
  `crates/argentum-desktop/src/market/` and the Android app in
  `crates/argentum-phone/src/market.rs`.
