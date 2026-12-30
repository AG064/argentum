# Local model add-on

Status: included in 0.1.0 for Windows desktop.

The Windows downloads do not include llama.cpp or any model. Local inference is an
optional add-on that you install from Settings > Providers, in the "Local model
add-on" section at the bottom of the page. You can remove it again. Argentum works
fully without it, and hosted providers and custom OpenAI-compatible servers do not
depend on it.

## What you see

1. The first-run provider screen offers "Run models on this computer: install
   llama.cpp, 38.9 MB, optional". It opens a review of the download, and "Not now"
   skips it. If Settings > Providers finds no runtime, the same offer is at the top
   of that page, with its size and what it needs. Neither starts a download.
2. The runtime and each model are separate downloads. Settings lists every model
   with each quantization on its own row, with its size and a fit badge for this
   computer: Fits on GPU, Needs offload, CPU only or Too large. A row marked Too
   large has no Download button.
3. "Review" lists every required file, its size, its host, how it is checked and
   the folder it goes to. For a model it also says how it would run here. The
   displayed transfer count and size are maximums: existing files are reused after
   their pinned checks pass.
4. Nothing is downloaded until you press "Download and install". That press
   approves only the files shown. The download runs in the background and shows a
   percentage. "Cancel download" stops the transfer and rolls it back, and a
   failure shows in place with the list as it was.
5. Once installed, "Remove runtime and listed models" stops the local model, then
   deletes the runtime and the models from the list below. Other model files you
   added stay.

The same steps work from a terminal with `argentum local` (see
`docs/CLI_GUIDE.md`), and `argentum doctor` prints how to install the runtime when
it is missing.

Installing does not start the model. The runtime starts only when you choose the
local model and approve it.

## While a model is loaded

A loaded model takes gigabytes of RAM, whichever model a chat uses.

- A memory icon stands beside the name of the model at the message box, from the moment
  the model begins to load until it is unloaded. It says which model it is and how much
  RAM it uses now. Press it to unload the model.
- The status bar shows the same number, when it is on.
- `argentum chat` shows it at the bottom, such as `5.2 GB in RAM`.

Closing Argentum always unloads the model. This holds for closing the window, for leaving
the terminal, and when Argentum crashes or is ended in the Task Manager: Windows then ends
the process of the model together with Argentum.

Ollama, LM Studio and a llama-server of your own are other programs. Argentum uses them,
but neither loads nor unloads what they hold.

## Without the add-on

If llama.cpp is selected and the add-on is not installed, Argentum says "the local
model add-on is not installed" and points you to Settings.

## Which llama.cpp build

llama.cpp publishes one archive for each platform and graphics backend, such as
CPU, Vulkan and CUDA on Windows. Argentum offers only an archive it has pinned by
size and SHA-256 and whose signed attestation it checks, so the choice is among
the pinned archives (`crates/argentum-update/src/runtime_choice.rs`). Today that
is the Windows x64 Vulkan build:

- With an NVIDIA, AMD or Intel GPU, the Vulkan build uses it through the normal
  graphics driver. An NVIDIA GPU needs no CUDA install. The CUDA build needs
  separate CUDA files and is not offered yet.
- With no GPU, the same build runs on the CPU, more slowly.
- On other platforms, Argentum offers no build and says so. Run your own
  llama-server and add it as a custom endpoint.

The review and `argentum local install-runtime` show the build and the reason.

## How fit is estimated

The fit badge uses the launcher's own rules (`crates/argentum-providers/src/local_fit.rs`),
the same ones as the model marketplace: the model file plus an estimated KV cache
for an 8,192-token context. A start uses more context when it fits, and its review shows
the estimate for that size.

| Badge | Rule |
| --- | --- |
| Fits on GPU | The file plus the cache is within GPU memory minus a 1 GiB margin (2 GiB with a vision projector). |
| Needs offload | Part must stay in system memory, which keeps 4 GiB free for Windows, and it fits there. |
| CPU only | No GPU was found and it fits in system memory. |
| Too large | It fits in neither, or is over the launcher's model size limit. |

It is an estimate. llama.cpp measures free memory again at every launch. Memory and
GPU are read locally and never sent.

## What is downloaded

| Item | Source | Checks |
| --- | --- | --- |
| llama.cpp b12650 prerelease, Windows x64, Vulkan | github.com/ggml-org/llama.cpp release | Pinned size and SHA-256, the publisher's signed attestation, then the runtime's own archive checks |
| Qwen3.5 0.8B, Q8_0 or Q4_0 | Hugging Face, ggml-org/Qwen3.5-0.8B-GGUF at a pinned commit | Pinned size and SHA-256 |
| Qwen3.5 2B, Q4_K_M, Q5_K_M or Q8_0 | Hugging Face, unsloth/Qwen3.5-2B-GGUF at a pinned commit | Pinned size and SHA-256 |
| Qwen3.5 4B, Q3_K_M, Q4_K_M, Q5_K_M or Q8_0 | Hugging Face, unsloth/Qwen3.5-4B-GGUF at a pinned commit | Pinned size and SHA-256 |
| Inkling-2-Mini AD-Q4_K with Uncensored LoRA | Hugging Face, AtomicChat at pinned commits | Base GGUF, LoRA GGUF and mmproj GGUF each have pinned size and SHA-256 |

Inkling is a 26.4B Mixture of Experts model with 3.4B active parameters. Its
model files total 17.21 GB. Argentum lets llama.cpp choose GPU placement at each
launch and enables `--fit`. llama.cpp measures currently available device memory,
places as many layers and MoE tensors on the GPU as its fit algorithm allows,
and leaves the rest in system memory. For models with an mmproj, Argentum sets a
2,048 MiB fit target to leave room for the projector and runtime allocations.
On an 8 GB GPU, full GPU residency cannot fit this model's weights, before
accounting for the KV cache and runtime workspace. The automatic split can use
the GPU for dense layers and the experts that fit, while keeping the remaining
experts in host memory.

MoE expert caching can improve token generation when some expert tensors remain
in host memory, but the best cache size depends on the GPU, system memory, model
and workload. Argentum leaves the cache disabled by default. llama.cpp provides
a cache tuner to measure cache sizes and CPU shares for a specific machine and
workload.

The mmproj file is passed to llama.cpp. Argentum's chat interface does not yet
attach images.

Argentum also passes `--no-op-offload`. When weights stay in system memory, such
as the experts of a large MoE model, llama.cpp would otherwise copy them to the
GPU for each prompt batch and reserve a compute buffer larger than an 8 GB card,
and the model would not start. With every layer on the GPU the flag changes
nothing.

Measured on Windows with an 8 GB GPU and 32 GB of system memory, Inkling at a
16K context put 25 of 49 layers on the GPU, used about 6.3 GB of GPU memory and
17.6 GB of process memory (8.5 GB private, the rest the mapped model file), and
generated about 5 tokens per second. At 8K, Argentum's own coding request does
not fit, so use 16K or more.

## Any local model

The add-on list is a convenience. Any `.gguf` file you put in `<data>/models/`
can be chosen as the llama.cpp model, and it is hashed and shown in the launch
approval like the listed ones.

To load adapters with a model, write a plain text file next to it named after
the model with `.adapters` added, such as `MyModel.gguf.adapters`:

```text
# Lines starting with # are skipped.
lora MyModel-LoRA.gguf
mmproj mmproj-MyModel-F16.gguf
```

Each line is `lora <file>` or `mmproj <file>`. The files must be in the same
folder. Up to eight LoRA files and one mmproj file are accepted. Every listed
file is hashed and shown, with its size and SHA-256, in the launch approval, and
nothing starts until you approve it. If the list or a file is wrong, the launch
stops and says which file and why.

The Inkling download writes `Inkling-2-Mini-AD-Q4_K.gguf.adapters` with its LoRA
and mmproj. Delete the `lora` line to run Inkling without the Uncensored LoRA.
Argentum keeps a list that already exists, and removing the add-on deletes it.

## Presets and speed settings

Argentum picks a preset for this computer from the GPU memory the model browser
reads: CPU only, GPU with 8 GB, GPU with 12 to 16 GB, GPU with 24 GB or more, or
Apple silicon. A preset sets the context size, the KV cache type and flash
attention. Each launch also passes:

- `--flash-attn`, so the KV cache can be quantized,
- `--cache-type-k` and `--cache-type-v`: `q8_0` for GPU presets, `f16` for CPU only,
- `--cache-reuse 256`, so the prompt prefix is reused between turns.

Sampler defaults come from the model family. Qwen3-Coder uses temperature 0.7,
top_p 0.8, top_k 20 and repetition penalty 1.05. Other models use llama.cpp's own
defaults. Each value can be overridden.

Run `argentum provider local-preset llama-cpp --list` to see the presets and the
values in use. Choose one with `--preset ID`, and set a single value with
`--setting KEY=VALUE`. The keys are `kv-cache`, `flash-attention`, `temperature`,
`top-p`, `top-k` and `repeat-penalty`. Picking a preset also sets the context size.
An empty value clears a choice. The choices are kept on this computer only and
nothing is sent off the machine.

## When a launch fails

Argentum shows the reason. A file problem names the file and what is wrong with
it. If llama-server stops before it is ready, Argentum shows its exit code and
the error lines it printed, such as a failed GPU memory allocation.

The pins are in `crates/argentum-update/src/addon.rs`. The runtime pin must match
the local runtime's own pin in `crates/argentum-providers/src/runtime_bundles.rs`.

## Publisher signature

The llama.cpp release workflow publishes a GitHub artifact attestation for each
build: a Sigstore bundle with a statement listing every file and its SHA-256.
Argentum checks it offline, before any download
(`crates/argentum-update/src/sigstore.rs`):

1. The signing certificate chains to the pinned Sigstore Fulcio root, for code
   signing, at the time the Rekor log recorded.
2. The certificate names the workflow
   `https://github.com/ggml-org/llama.cpp/.github/workflows/release-publish.yml@refs/heads/master`
   and the issuer `https://token.actions.githubusercontent.com`.
3. The statement's signature verifies with the certificate's key.
4. Rekor's signed entry timestamp verifies with the pinned Rekor key, and the log
   entry is for this statement, signature and certificate.
5. The statement lists the runtime archive's file name with the pinned SHA-256.

The bundle and trust material are in `crates/argentum-update/pins/`.

Limits:

- The Merkle inclusion proof is not checked. The signed entry timestamp is Rekor's
  promise of inclusion, which is what the time check needs.
- Hugging Face publishes no signature for model files, so models rest on their
  pinned SHA-256 alone. The Review text says so.

## Where files go

Under the Argentum data folder (`<data>`):

- Runtime: `<data>/runtimes/llama-cpp/v0.4.0/vulkan-x64/bundle.zip`
- Models: `<data>/models/`
- Temporary files: `<data>/addons/`

Installing goes in this order. The runtime and each model are installed
separately; installing a model does not download the runtime, and installing the
runtime does not download a model.

1. Leftovers from an earlier attempt are rolled back.
2. For the runtime, the attestation is checked.
3. Each missing file downloads into `addons/staging/` as a `.partial` file and is
   kept only if its size and SHA-256 match. The runtime archive must also pass
   the check the runtime repeats before every launch.
4. A journal lists the paths about to be placed. The files are moved into place.
5. Deleting the journal completes the install.

A failure or cancellation before step 5 removes what the attempt added. If the
process is killed, the next start rolls back using the journal.
