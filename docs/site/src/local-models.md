# Run a local model

You can run a model on your own computer, with no API key and no requests leaving
the machine. Small local models are fine for questions and small edits, and much
weaker than hosted models for larger coding tasks.

## Option 1: the local model add-on (Windows)

The Windows app can install llama.cpp and models for you. They are separate,
optional downloads, and nothing downloads until you review it and press the button.

1. On first run, the provider screen offers **Run models on this computer**. You can
   also open Settings > Providers: when llama.cpp is not installed, the offer is at the
   top of the page. It shows the download size (38.9 MB), the build chosen for your
   graphics card and why, and what it needs.
2. Press **Install llama.cpp**, read the review (source, size, checks, folder), then
   press **Download and install**. A percentage shows while it downloads, and
   **Cancel download** stops it and removes the partial file.
3. Under **Local models** in Settings > Providers, each model is listed with each
   quantization on its own row, with its size and a badge for this computer: **Fits
   on GPU**, **Needs offload**, **CPU only** or **Too large**. Pick one, press
   **Download**, review it, and confirm. Models you do not pick are never downloaded.
4. When the download is done, Argentum shows how the model will start: the program, the
   model file and its checksum, the context size, and the memory it may use. Press
   **Start model** to approve it. Downloaded models are listed under **On this computer**
   with **Use** and **Stop**. A model stops when Argentum closes, so start it again the
   next time.

Any other GGUF model comes from **Model marketplace**, on the same page: search Hugging
Face, open a model, pick a file, review it and download it. It then starts the same way.

Argentum starts a model with the largest context, up to 64K tokens, that fits your
graphics card, and with 32K if part of the model must run in system memory. An agent with
tools needs that room: its instructions alone take about 6,000 tokens. Pick another
size under **Context size**.

The badge is an estimate from the model file size and its context cache, against your GPU
and system memory. Your memory and GPU are read locally and
never sent. If a refresh or download fails, the message shows in place and Settings
stays usable.

From a terminal, `argentum local status`, `argentum local install-runtime`,
`argentum local models` and `argentum local download MODEL_ID` do the same.
`argentum local search WORDS` searches Hugging Face, `argentum local download OWNER/NAME`
lists a model's files, and adding a file or quantization downloads it. `argentum local use`
lists the downloaded models, and with a file name selects one for the project; `argentum
chat` then asks before it starts. `argentum doctor` says how to install the runtime when it is missing.

**Remove runtime and listed models** stops the local model and deletes the runtime and
the listed models. A graphics card with a current Vulkan driver makes local models
faster.

## Option 2: a server you already run

If you already use LM Studio, Ollama, vLLM or llama-server, pick its preset in
Settings > Providers:

| Server | Default address |
| --- | --- |
| LM Studio | `http://127.0.0.1:1234/v1/` |
| Ollama | `http://127.0.0.1:11434/v1/` |
| vLLM | `http://127.0.0.1:8000/v1/` |

For any other server, choose **OpenAI compatible** and give its address, model
name and context size.

## Use a model on your computer from your phone

1. Start the server so it listens on your network, for example:

   ```sh
   llama-server -m model.gguf --host 0.0.0.0 --port 8080 --ctx-size 32768
   ```

2. On the phone, choose **OpenAI compatible** and enter
   `http://<pc-address>:8080/v1`, the model name and the same context size.

Use plain `http://` only on a network you trust.

More detail is in
[Local model add-on](https://github.com/AG064/argentum/blob/development/docs/LOCAL_MODEL_ADDON.md).
