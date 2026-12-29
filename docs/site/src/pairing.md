# Pair a phone

Two devices with Argentum in the same network can know each other, so that one can send
tasks to the other.

## Pair them

1. On one device, open **Settings > Devices**. It shows an address.
2. On the other one, open **Settings > Devices**, press **Pair a device** and enter that
   address.
3. Both show a number with six digits. Go on only when both numbers are the same.

![Pairing two devices](images/pairing.webp)

Pairing gives no permission. Each device keeps its own keys, settings and approvals, and
**Forget** ends the pairing.

## Send a task to the other device

1. On the device that should do the work, turn on **Let paired devices control Argentum**.
2. On the computer, connect in a terminal with the address it shows:

   ```powershell
   argentum device connect 192.168.0.3:47911
   ```

3. Write one request in each line, for example:

   ```json
   {"protocol_version":1,"request_id":"1","type":"command","command":{"kind":"submit_task","prompt":"Summarize README.md"}}
   ```

The work uses the provider, the permissions and the approvals of the device it runs on. A
paired device can send tasks, stop a run and look through chats. It can never change
settings, keys or permissions, and never answer a permission question.

There is no screen for steering another device yet. The requests are the same as for
[the JSONL server](jsonl-server.md), and all commands are in
[pair devices](https://github.com/AG064/argentum/blob/development/docs/CLI_GUIDE.md#pair-devices-and-control-one-from-another).
