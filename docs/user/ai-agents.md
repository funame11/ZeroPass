# Letting an AI agent sign in for you

`zp-broker` is an MCP server (standard input and output) through which an AI agent can ask ZeroPass to sign it in to a website with one of your logins. The agent never receives a password: it gets a tab that is signed in.

## Set it up

1. Register the server with your agent, for example Claude Code:

   ```powershell
   claude mcp add zeropass -- "C:\Program Files\ZeroPass\zp-broker.exe"
   ```

   or, for clients configured with JSON:

   ```json
   { "mcpServers": { "zeropass": { "command": "C:\\Program Files\\ZeroPass\\zp-broker.exe" } } }
   ```

2. Add the [ZeroPass extension](guide.md#the-browser-extension) to the browser the agent drives.

## What happens

1. The agent asks for a sign-in. You approve it on your own device, with Windows Hello or in the ZeroPass app on a paired phone.
2. When the agent opens the site in its browser, the extension signs in there by itself. It opens the sign-in page, fills in the user name and password, sends them and checks that it worked. It asks you again before it fills in a one-time code.
3. If signing in fails, it empties the fields first, and does not try again.

The first sign-in after that browser starts asks you to confirm the browser too; the next ones need only your approval.

## What to keep away from the agent

- **JavaScript in its pages, its network traffic and its DevTools.** Any of these could let it read what ZeroPass fills in.
- **Your confirmations.** An agent with a shell gets no secret from ZeroPass unless you confirm, so refuse a question you did not cause. To keep such an agent apart for certain, run it as another user of the computer or in a sandbox.

How it works in detail, and what it cannot prevent: [broker.md](../spec/broker.md) (in Japanese).

## See and end requests

Every request is recorded. To see them, and to end one that waits, was approved or is signing in:

- in the desktop application, open **AI sign-ins**;
- on a paired phone, open **Devices > AI sign-in requests**;
- in a terminal, run `zp-cli agent log` and `zp-cli agent revoke <ID>` (`--all` for every open request).

Locking the vault ends them too.
