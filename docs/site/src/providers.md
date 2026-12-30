# Choose a model

Argentum works with the model you choose: from a ChatGPT plan, from one of more than 40
providers, or on your own computer. The model must be able to call tools to work as an
agent. Nearly all current ones can.

## Which way suits you

| You have | Choose |
| --- | --- |
| A ChatGPT Plus or Pro plan | **ChatGPT**, and sign in with your browser |
| A key from a provider | The provider in the list. DeepSeek, OpenCode Go and OpenRouter are tested with Argentum, and the others should work |
| A graphics card with 8 GB or more | [A model on this computer](local-models.md) |
| A server of your own | **Your own server**, with its address and the name of the model |

Amazon Bedrock and Google Vertex AI are not supported, because they need a cloud sign-in
instead of a key.

## Add a provider

1. Open **Settings > Models > Add a provider**.
2. Choose the provider. **Get a key** opens the page where it gives you one.
3. Paste the key and press **Add**.

![Adding a provider](images/add-provider.webp)

The key goes to the credential store of your system. It is never shown again and is only
sent to the address of its own provider. **Test** on the page of the provider checks the
connection.

## Choose the model

Click the model in the message box. The list shows the models of all your providers, with
their prices where they are known, and the thinking level below.

![The list of models](images/models.webp)

Small icons show what a model takes in: text, pictures, audio, video and files. Point at them
to read the words. They come from the provider. A question mark means that the provider does
not say whether the model reads pictures.

To send pictures, turn on **Images** in the Marketplace. A model that reads only
text refuses them before anything is sent. If it is not known, you can try. If you know that a
model reads pictures, write its name under **Settings > Models > Other models that read
images**. Argentum sends text and pictures today, and no audio or video.

## A model for each task

**Settings > Models > For each task** can use a cheaper model for simple work: for later
requests of a run, for summaries, for the names of chats, for helpers, or a larger one for
plans. What is not set uses the model of the chat.

If you choose a model of another provider, that provider receives what the task needs, and
the row says so.

## In a terminal

```powershell
argentum provider presets
argentum provider add deepseek
argentum provider credential set deepseek
argentum provider select deepseek
```

`provider credential set` reads the key from standard input. Never put a key into a command
line. Every provider with its address and default model is in
[Providers](https://github.com/AG064/argentum/blob/development/docs/PROVIDERS.md).
