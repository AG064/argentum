# Run a local model

A model on your own computer needs no key, costs nothing, and sends nothing anywhere.
Small models are good for questions and small edits, and weaker than hosted ones for large
changes.

## On Windows, from the Marketplace

1. Open the **Marketplace** and look at **Models**. Each one says how it fits this
   computer: in the memory of the graphics card, partly in main memory, or not at all.
2. Open a model and choose its size. A larger file answers better and needs more memory.
3. **Read pictures** gets a second file that lets the model see. Turn it off to save space.
4. Press **Get**. The engine, llama.cpp, comes with the first one.
5. Choose the model in the message box. Argentum shows what it will start and asks once.

![A model for this computer](images/local-model.webp)

The first start offers the same: it picks the first tested model that fits your graphics
card. You can go on while it downloads.

**Search Hugging Face** finds other models. Any model in the GGUF format with tool calling
can work, and Argentum downloads only what you choose.

## Look after it

**Settings > Models > Local models** starts and stops a model, measures its speed, and
removes files you no longer need. A model runs until you stop it or close Argentum.

While a model is loaded, a memory icon stands beside the name of the model at the message
box. It says which model it is and how much RAM it uses, and **Unload** gives that memory
back. Closing Argentum always unloads the model.

![Local models in the settings](images/local-models.webp)

**Fine tuning** on the same page is for those who know what they are looking for. The
automatic values suit most computers.

## With a server you already run

LM Studio, Ollama, vLLM and llama-server work too, on every system. Choose them under
**Settings > Models > Add a provider**:

| Server | Address |
| --- | --- |
| LM Studio | `http://127.0.0.1:1234/v1/` |
| Ollama | `http://127.0.0.1:11434/v1/` |
| vLLM | `http://127.0.0.1:8000/v1/` |

Set the context size of the server to at least 32,768 tokens. The instructions and tools of
an agent alone take several thousand.

## From your phone

Start the server on your computer so that your network can reach it:

```sh
llama-server -m model.gguf --host 0.0.0.0 --port 8080 --ctx-size 32768
```

On the phone, choose **Your own server** and enter `http://ADDRESS-OF-THE-COMPUTER:8080/v1`.
Do this only in a network you trust.

More detail is in
[Local model add-on](https://github.com/AG064/argentum/blob/development/docs/LOCAL_MODEL_ADDON.md).
