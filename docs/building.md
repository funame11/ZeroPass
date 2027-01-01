# Build from source

## What you need

- [Rust](https://rustup.rs): `rust-toolchain.toml` picks the version
- [Node.js](https://nodejs.org) 24, for the desktop application's page and the browser extension
- On Windows: the Visual Studio C++ build tools and the Windows SDK

## The Windows package

```powershell
# The package, its setup and its zip, in target\package
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package-windows.ps1

# Install it for every user of this PC (Windows asks for administrator rights)
.\target\package\ZeroPass-<version>-windows-x64-setup.exe
```

To use ZeroPass, install it: its programs trust each other by the folder they are in, and only administrators can change `C:\Program Files\ZeroPass`. To try a change without installing, see [apps/desktop](../apps/desktop/README.md).

## Compare with a release

The build is reproducible: the same commit, built with the same tools, gives the same files.

1. Check out the release's tag. The release's `buildinfo.txt` names the commit and the tools it was built with.
2. Build the package as above.
3. Compare it with the release's zip. Code signatures are left out of the comparison:

   ```powershell
   .\scripts\compare-packages.ps1 -Reference <the release's zip> -Candidate .\target\package\ZeroPass-<version>-windows-x64
   ```

## Tests

```sh
cargo test --workspace          # the Rust programs and crates
cd apps/desktop && npm ci && npm run check && npm test
cd apps/extension && npm ci && npm run check && npm test
```

The end-to-end tests are described in [apps/desktop](../apps/desktop/README.md) and [apps/extension](../apps/extension/README.md). The Android app has [its own instructions](../apps/android/README.md) (in Japanese).

## Where things are

| Folder | What is in it |
|---|---|
| `crates/` | Libraries: cryptography, the vault, sync, pairing, transports, the sandbox |
| `bins/` | Programs: the vault daemon, the sync daemon, the command line, the setup, the updater, the agent broker |
| `apps/` | The desktop application, the browser extension and the Android app |
| `packaging/` | What the Windows package adds to the programs: installing and uninstalling |
| `scripts/` | Building, comparing, signing and testing the package |
| `fuzz/` | Fuzz targets |
| `docs/` | [The documents](README.md) |
