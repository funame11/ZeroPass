<sub><b>English</b> · <a href="ja/install.md">日本語</a></sub>

# Install, update, uninstall

| To do this | Go to |
|---|---|
| Install ZeroPass | [Install](#install) |
| Make sure a download is genuine | [Check a download](#check-a-download) |
| Get a newer version | [Update](#update) |
| Remove ZeroPass | [Uninstall](#uninstall) |
| Build it yourself | [Build from source](../building.md) |

## What you need

- **Windows 11 on x64.** Windows 10 may work, but has not been tried. There is no package for Linux or macOS.
- **Administrator rights**, once per installation.
- **Windows Hello** for your Windows account, for one-time codes and passkeys. A PIN is enough: Settings > Accounts > Sign-in options. Without it, ZeroPass keeps logins and notes only, until you set it up.
- **Chrome, Edge or Firefox**, for the browser extension.
- **Android 8.0 or later with a screen lock**, for the phone app. It is not published yet ([The Android app](guide.md#the-android-app)).

## Install

There are three ways. All of them install the same files.

### One line

In PowerShell (not as administrator), run:

```powershell
irm https://github.com/funame11/ZeroPass/releases/latest/download/install-zeropass.ps1 | iex
```

It downloads the setup of the latest release and checks that it is the file the release names (its SHA-256). If the [GitHub CLI](https://cli.github.com) is installed and signed in, it also checks that this repository built it. Then it runs the setup.

### The setup

Download `ZeroPass-<version>-windows-x64-setup.exe` from the [latest release](https://github.com/funame11/ZeroPass/releases/latest) and run it. When it is done, it offers to open ZeroPass.

Beta releases are not code-signed yet, so Windows may warn about them. SmartScreen says that it does not know the publisher: choose **More info**, then **Run anyway**. Where Smart App Control is on, it may refuse to run them.

### The zip

Download `ZeroPass-<version>-windows-x64.zip`, extract it, and in the extracted folder run:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

### After installing

Open **ZeroPass** from the Start menu and [create your vault](guide.md#create-your-vault). Then [add the browser extension](guide.md#the-browser-extension).

If the setup fails, it says why. With `--quiet`, which the one line uses, it leaves what it wrote in `C:\Program Files\ZeroPass Setup\setup.log`.

## What the installer changes

- The programs go to `C:\Program Files\ZeroPass`, for every user of the PC. Only administrators can change that folder, and ZeroPass trusts its own programs by that place ([ADR-0008](../adr/0008-windows-installation.md), in Japanese).
- ZeroPass is added to the Start menu and the `PATH`, and its uninstaller to "Installed apps".
- It starts at logon for each user who has a vault.
- Windows Firewall lets the sync daemon accept connections from your local subnet.

Your vault is not there: it is in `%LOCALAPPDATA%\ZeroPass\Vault`, for your account only.

## Check a download

With the GitHub CLI, before you run the file:

```powershell
gh attestation verify ZeroPass-<version>-windows-x64-setup.exe --repo funame11/ZeroPass
```

It shows the workflow run and the commit that built the file, and fails if the file was not built there. Comparing `Get-FileHash` with the release's `SHA256SUMS` only shows that the download is complete, not where it came from.

To check a release's update information, download `update.json` and `update.json.minisig` from it and run:

```powershell
minisign -Vm update.json -P RWR2s0BwcOWGab2Q/MgJlrvdRTsyGVu5uQiMi5R9rv0ztLVsi63Rq2t+
```

You can also [build the same files yourself and compare](../building.md#compare-with-a-release).

## Update

ZeroPass checks for updates when it opens, at most once in 20 hours. When a newer release is out, a box in the window's corner says so:

- **Update** downloads that release's setup, checks that it is the file named by the release's update information, which the project's owner signs, and runs it. Windows asks for administrator rights. ZeroPass closes while the new version is installed, and the setup offers to open the new version. Your vault is kept, and locks.
- **Not now** hides the box until ZeroPass opens again.

In **Settings > Updates** you can turn the check off, or check now. To check, ZeroPass asks GitHub for the update information of its latest release: GitHub sees your computer's address and the version installed, nothing about your vault. ZeroPass offers only a newer release, and only one whose update information the owner signed. A check that fails (offline, say) shows nothing; **Check now** says why.

In a terminal: `zp-update check`, `zp-update install`, `zp-update settings --automatic off`.

You can always update by installing the new release in any of the ways above. Your vault is kept; a running ZeroPass is ended first and locks.

If **Check now** says that this build holds no key to check updates with, it cannot tell you of new versions. Watch the [releases](https://github.com/funame11/ZeroPass/releases) instead (on GitHub: **Watch > Custom > Releases**, or the feed `https://github.com/funame11/ZeroPass/releases.atom`). Security fixes are announced there and in the repository's security advisories.

## Uninstall

**Installed apps > ZeroPass > Uninstall**, or:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Program Files\ZeroPass\uninstall.ps1"
```

Your vault is kept in `%LOCALAPPDATA%\ZeroPass\Vault`. To remove it too, delete that folder, after revoking this device from another one if the vault lives on elsewhere.
