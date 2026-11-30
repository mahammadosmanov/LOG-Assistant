# LOG Assistant

A Windows system-tray app that lets two people take turns in one shared Excel file (`LOG.xlsx` or similar) on a network folder without conflicts.

- **Never modifies the Excel file.** It only reads Excel's lock file (`~$`) and keeps its own coordination data.
- **No server, database or subscription.** Coordination data lives in a hidden `.log-assistant` folder next to the Excel file.
- **Updates are signed.** The app installs only versions whose signature matches its embedded public key.

## Features

- **Excel lock detection:** Opening Excel sets your status to "in LOG"; closing it releases the lock. Brief lock flicker during saves is filtered (2.8 s debounce).
- **Atomic lock:** The lock file is published as a complete record, so two people cannot enter at the same time.
- **Priority handoff:** When someone leaves, a waiting person gets 45 s priority.
- **Clock-skew tolerance:** A live user is never shown as offline and a lock is never treated as stale because two PCs' clocks differ. Staleness is measured by whether the other side's heartbeat value keeps changing, on your own clock.
- **Ghost-lock warning:** If someone opened Excel while the app was not running, the owner name from `~$` is shown.
- **Updates:** Checked at startup and every 6 hours. When a new version is found you are notified; installation starts only when you confirm, and never while you are inside LOG.
- **Simulation mode:** Test two-person scenarios on one PC (Settings > Preview section).

## Development

Requirements: Node.js 22+, Rust (MSVC toolchain), WebView2 on Windows.

```bash
npm install
npm test          # Rust tests + UI test
npm run dev       # run in development
```

Windows installer:

```bash
npm run build     # produces NSIS and MSI bundles under src-tauri/target/release/bundle/
```

Because the build produces signed update artifacts, a private signing key is required:

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$HOME\.tauri\log-assistant.key"
```

## How updates work

1. The app checks `https://github.com/mahammadosmanov/LOG-Assistant/releases/latest/download/latest.json`.
2. If a newer version exists, it is announced on the main screen and in Settings, with release notes.
3. Installation starts only after two clicks. The package signature is verified against `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`; unsigned or modified packages are rejected.
4. The app restarts after installation.

Updates work with the installed builds (NSIS setup or MSI). A portable, non-installed executable cannot update itself.

## Releasing

1. Set the same version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`.
2. Push the changes to `main` and create a `vX.Y.Z` tag.
3. The `Release` GitHub Actions workflow runs tests, signs the build and creates a **draft** release.
4. Review the draft and click **Publish**. Installed apps only see the latest published release.

One-time secret setup (by a maintainer):

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/log-assistant.key
```

If the private key is lost, existing installations can no longer accept new updates. Never commit the key; `.gitignore` excludes `*.key` files.

## Known limits

- Windows-only behaviour (registry autostart, Excel window detection) has been compile-checked but not run on Windows.
- Lock and heartbeat logic relies on a shared network folder. Open risks are listed in [AUDIT.md](AUDIT.md).
