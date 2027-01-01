<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128.png" alt="" width="96">
</p>

<h1 align="center">ZeroPass</h1>

<h3 align="center">A password and passkey manager with no server and no account.</h3>
<p align="center">Your vault stays on your own devices. They sync directly with each other, over your Wi-Fi or Bluetooth.</p>

<p align="center">
  <a href="#install"><b>Install</b></a> · <a href="#what-it-does">What it does</a> ·
  <a href="#get-started">Get started</a> · <a href="#security">Security</a> ·
  <a href="#ai-agents">AI agents</a> · <a href="#help">Help</a>
</p>

<p align="center">
  <a href="https://github.com/funame11/ZeroPass/releases/latest"><img src="https://img.shields.io/github/v/release/funame11/ZeroPass?label=download&color=1d4ed8" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="GPL 3.0 license"></a>
  <a href="#what-you-need"><img src="https://img.shields.io/badge/platform-Windows%2011-8250df" alt="Windows 11"></a>
  <a href="docs/building.md"><img src="https://img.shields.io/badge/Rust-1.99%2B-d9703c" alt="Rust 1.99+"></a>
</p>

<p align="center"><sub><b>English</b> · <a href="README.ja.md">日本語</a></sub></p>

<p align="center">
  <img src="docs/media/logins.png" alt="The ZeroPass window: a list of logins, and one of them open with its password hidden" width="760">
</p>

> **This is a beta.** ZeroPass has not had an external security audit, and its releases are not code-signed yet. Keep another way into the accounts that matter most to you.

## Install

Run this in PowerShell. Windows asks for administrator rights once.

```powershell
irm https://github.com/funame11/ZeroPass/releases/latest/download/install-zeropass.ps1 | iex
```

Then open **ZeroPass** from the Start menu and create your vault.

Prefer a file to click? Download the setup (`ZeroPass-<version>-windows-x64-setup.exe`) from the [latest release](https://github.com/funame11/ZeroPass/releases/latest). Windows may say that it does not know the publisher: choose **More info**, then **Run anyway**.

[Full install guide](docs/user/install.md) · [Check what you download](#check-what-you-download) · [Build from source](docs/building.md)

### What you need

| | |
|---|---|
| **System** | Windows 11 (x64) |
| **One-time codes and passkeys** | Windows Hello. A PIN is enough |
| **Filling in websites** | Chrome, Edge or Firefox |
| **Phone** | An Android app exists, but is not published yet: you have to [build it](apps/android/README.md) |

There is no package for macOS, Linux or iOS.

## What it does

| | |
|---|---|
| **Logins and notes** | Opened by your master password. Import from Chrome, Edge, Firefox, Bitwarden or 1Password |
| **One-time codes and passkeys** | Opened only by Windows Hello. Someone who learns your master password still does not get them |
| **Browser extension** | Fills in, saves and updates logins, and only on the site each one belongs to |
| **Sync** | Directly between your devices when they are near each other. Nothing goes over the internet |
| **Recovery** | A recovery key on paper, and daily backups that only that key opens |
| **AI agents** | Can ask to be signed in to a site. You approve, and the agent never gets the password |

## Get started

1. **Create your vault.** Choose a master password of at least 12 characters, and confirm with Windows Hello.
2. **Make a recovery kit**: **Settings > Recovery kit**. Write the key down on paper, then choose a folder for backups. Nobody can reset your password for you.
3. **Bring your passwords**: **Settings > Import**.
4. **Add the browser extension.** It is not in the browsers' stores yet, so load it from the installed copy:
   - **Chrome or Edge**: open `chrome://extensions` or `edge://extensions`, turn on **Developer mode**, choose **Load unpacked** and pick `C:\Program Files\ZeroPass\browser-extension\chrome`.
   - **Firefox**: see the [user guide](docs/user/guide.md#the-browser-extension). Firefox forgets the extension when it closes.
5. **Add another device**: **Devices > Add a device**.

The [user guide](docs/user/guide.md) explains each step.

## Security

- **No server, no account.** There is nothing of yours on a machine we control, so nothing there to steal.
- **Keys stay away from the network.** The program that holds them runs in a sandbox with no network access. The programs that talk to the network or the browser hold no vault keys.
- **The internet is used for one thing**: asking GitHub whether a newer version is out, at most once in 20 hours. You can turn it off in **Settings > Updates**.

It cannot protect you from everything, such as malware with administrator rights. Read [how ZeroPass protects your vault, and what it cannot do](docs/user/security.md).

Found a vulnerability? Please [report it privately](SECURITY.md).

### Check what you download

The one-line install checks the setup's SHA-256. If the [GitHub CLI](https://cli.github.com) is signed in, it also checks that this repository built it. To check any file of a release yourself:

```powershell
gh attestation verify <file> --repo funame11/ZeroPass
```

ZeroPass offers an update only if the project's owner signed its information (`update.json`) with this [minisign](https://jedisct1.github.io/minisign/) key, key ID `6986E5707040B376`:

```
RWR2s0BwcOWGab2Q/MgJlrvdRTsyGVu5uQiMi5R9rv0ztLVsi63Rq2t+
```

Builds are reproducible, so you can also [build the same files yourself and compare](docs/building.md#compare-with-a-release).

## AI agents

ZeroPass includes an MCP server, `zp-broker`. Through it, an AI agent can ask to be signed in to a website with one of your logins. Register it with your agent, for example Claude Code:

```powershell
claude mcp add zeropass -- "C:\Program Files\ZeroPass\zp-broker.exe"
```

You approve each request with Windows Hello, and the ZeroPass extension signs in by itself. [Read this first](docs/user/ai-agents.md): an agent that can run JavaScript in the page or read its network traffic could still see what is filled in.

## Help

| Using ZeroPass | How it works |
|---|---|
| [Install, update, uninstall](docs/user/install.md) | [Security overview](docs/user/security.md) |
| [User guide](docs/user/guide.md) | [Build from source](docs/building.md) |
| [Backup and recovery](docs/user/recovery.md) | [Design documents](docs/README.md) (Japanese) |
| [When something does not work](docs/user/guide.md#when-something-does-not-work) | [Changelog](docs/CHANGELOG.md) |

Report a bug or send feedback in [Issues](https://github.com/funame11/ZeroPass/issues). Never attach your vault file, an export or a recovery key.

ZeroPass is free software under the [GNU General Public License, version 3](LICENSE). It comes without any warranty.
