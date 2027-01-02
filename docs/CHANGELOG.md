# Changelog

Newest first. Download: [Releases](https://github.com/funame11/ZeroPass/releases).

## 0.1.0-beta.2 (2027-01-02)

A clearer desktop application, and a new icon.

- **A new look** for the desktop application: a side bar in groups with icons, clearer login and code screens, better contrast, and a menu that shrinks in a narrow window.
- **First steps** after creating a vault: recovery kit, backups and import, one after the other.
- **The approval of an AI sign-in** shows the site first and lists what happens if you approve.
- **Shortcuts**: Ctrl+N for a new login or note, Ctrl+L to lock.
- **A new icon**, also for the browser extension.

## 0.1.0-beta.1 (2027-01-02)

The first beta, for Windows 11 (x64).

- **Vault**: logins, secure notes, one-time codes and passkeys, encrypted on your own devices. The master password opens logins and notes; Windows Hello opens one-time codes and passkeys.
- **Browser extension** for Chrome, Edge and Firefox: fills in, saves and updates logins, fills in one-time codes, and creates and uses passkeys. It is not in the browsers' stores yet: load it from the installed copy.
- **Sync** directly between your devices, over the local network or Bluetooth.
- **Import** from Chrome, Edge, Firefox, Bitwarden and 1Password, and an encrypted export.
- **Recovery**: a recovery key on paper, and daily backups that only it opens.
- **AI agents** can ask, through an MCP server, to be signed in to a website. You approve each request, and the agent never receives the password.
- **Updates**: ZeroPass says when a newer release is out, and installs it if you choose to.

Known limits:

- No external security audit yet.
- The releases are not code-signed, so Windows may warn about them.
- The Android app is not published. It can be built from source.
- Firefox removes the extension when it closes.
