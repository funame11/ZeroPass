<!--
The release workflow starts the notes of a draft release from this file, with
{version} replaced. Write what changed (docs/CHANGELOG.md), in Japanese too,
check the rest, then publish the draft.
-->

(Say in a sentence or two what {version} brings. For a security fix, say which versions are affected.)

## Install or update

Run this in PowerShell. Windows asks once for administrator rights.

```powershell
irm https://github.com/funame11/ZeroPass/releases/latest/download/install-zeropass.ps1 | iex
```

Or download `ZeroPass-{version}-windows-x64-setup.exe` below and run it. This release is **not code-signed** yet, so Windows may warn about it: choose **More info**, then **Run anyway**.

Then open **ZeroPass** from the Start menu. If you already use it, choose **Update** when it offers this release, or install it the same way: your vault stays as it is.

You need Windows 11 on x64. See the [install guide](https://github.com/funame11/ZeroPass/blob/v{version}/docs/user/install.md).

## What's new

(Write what changed.)

## Check what you downloaded

- **Where it was built**: `gh attestation verify ZeroPass-{version}-windows-x64-setup.exe --repo funame11/ZeroPass` shows the workflow run and the commit that built the file. The same works for every file of the release but `update.json.minisig`, which the owner adds.
- **Checksums**: `SHA256SUMS` lists the SHA-256 of every file the workflow made.
- **Update information**: `update.json` names the setup with its size and SHA-256, and `update.json.minisig` is the owner's minisign signature of it (the public key is in the [README](https://github.com/funame11/ZeroPass#check-what-you-download)). ZeroPass checks both before it offers this release.
- **Build it yourself**: the build is reproducible. `ZeroPass-{version}-windows-x64.buildinfo.txt` names the commit and the tools, and [building.md](https://github.com/funame11/ZeroPass/blob/v{version}/docs/building.md#compare-with-a-release) says how to compare.

The zip holds the same files as the setup. `ZeroPass-{version}-sbom.zip` holds the software bills of materials (CycloneDX).

---

**日本語**: (何が変わったかを短く書く。)上のコマンドで導入、更新できます。[導入の説明](https://github.com/funame11/ZeroPass/blob/v{version}/docs/user/ja/install.md)
