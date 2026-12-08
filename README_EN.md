# Usage Ball

[中文 README](README.md)

Usage Ball is a Tauri desktop widget for Windows. It shows quota, local token activity, and project folders for Codex and Antigravity CLI. Claude Code is shown as signed out and reserved for a future integration.

![Usage Ball dashboard with sample data](docs/用量面板.png)

## Download and install

1. Open [GitHub Releases](https://github.com/arklee9007/usage-ball/releases) and download the [Batch 2 Windows x64 installer](https://github.com/arklee9007/usage-ball/releases/download/v1.0.1-batch2/Usage-Ball-1.0.1-x64-batch2-setup.exe).
2. Run the installer and open **Usage Ball** from the desktop shortcut. Installation requires administrator privileges and installs WebView2 if needed.
3. To upgrade, quit Usage Ball from the orb menu and run the installer. The usage database lives at `%LOCALAPPDATA%\Usage Ball Data\usage-v1.sqlite3`. Use `/S /UPDATE` for a silent upgrade. New installations start at Windows sign-in by default. Upgrades preserve the existing setting.

## Usage

- Click the orb to open or close the panel. Drag it to a work-area edge to tuck it away and click the exposed strip to restore it.
- Use **立即同步** to sync immediately. **同步设置** offers 1-, 3-, 6-, 12-, and 24-hour intervals and an option to sync at app startup.
- The account picker shows locally recorded Codex and Antigravity accounts. Historical accounts show cached quotas with a sync timestamp. Change the active login in its client and sync again.
- **项目快照** lists project workspaces from sessions and lets you add an existing directory by path. The pin controls whether the panel stays on top.

See the [user guide (Chinese)](docs/使用说明.md).

## Build from source

Use Windows x64, Node.js 20.19+ or 22.12+, Rust stable MSVC, Visual Studio C++ Build Tools, and WebView2.

```powershell
npm ci
npm run tauri -- dev
npm run tauri -- build
```

Find the NSIS installer in `src-tauri/target/release/bundle/nsis/`. Run `cargo test --manifest-path src-tauri/Cargo.toml` to test the backend.

## Data and authentication

Session imports and the usage database stay on your machine. Online sync reads official quota services and uses existing CLI sign-ins for account verification when available. If an older Codex app-server omits the reset count, Usage Ball can read it from the official ChatGPT service using the existing login for the same workspace.

[MIT License](LICENSE) © 2026 arklee9007
