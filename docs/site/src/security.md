# Security model

Argentum works for one person: you. It limits what the agent can do for you, and it treats
everything that comes from a model, a tool or a web page as untrusted.

## What protects you

- **Your permissions decide.** Nothing the model writes and nothing it reads can give it
  more than you allowed.
- **Files stay in the project.** Paths that leave the folder, or pass through a symbolic
  link, are refused, except in Full access.
- **It asks first.** Changes, commands, network access and other programs need your yes,
  unless your mode allows them. A yes covers exactly what was shown.
- **Edits are checked.** An edit must match the file the agent read. If the file changed
  in the meantime, the edit is refused. Every change is recorded and can be restored.
- **Commands are contained.** They run with a cleared environment and limited output. On
  Windows they also have limits on memory and processor time, and end with Argentum.
- **The network is closed at first.** Without a module or a server that you turned on, the
  agent reaches only the provider of your model.
- **Keys stay with your system,** in Windows Credential Manager or the Android Keystore. A
  key goes only to its own service.
- **Exports leave out secrets.** Saved keys and values known to be secret are removed.

## What it does not protect against

- Argentum is not a sandbox of the operating system. A program that you allow runs with
  the access of your account, and so does everything in Full access.
- What goes to a provider or a service is handled under its terms.
- Chats are kept in a database on your computer. Your account's file permissions protect
  it, and Argentum does not encrypt it.
- Malware, or another person who uses your account, can read it.

## What Argentum contacts

- the provider of the model you chose
- services and servers that you turned on in the Marketplace
- websites that you or the agent open, after your yes
- GitHub, when you press **Check for updates** or get a skill that others publish
- Hugging Face, GitHub and npm, when you download a model, a voice, the engine or a server

There is no telemetry, and nothing is contacted in the background.

The full policy, and how to report a vulnerability in private, is in
[SECURITY.md](https://github.com/AG064/argentum/blob/development/SECURITY.md). The
reasoning behind it is in
[ASSURANCE_CASE.md](https://github.com/AG064/argentum/blob/development/docs/ASSURANCE_CASE.md).
