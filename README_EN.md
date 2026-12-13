# Usage Ball

[中文 README](README.md)

Usage Ball is a floating Windows desktop widget for checking remaining quota, token usage, and project activity in Codex and Antigravity CLI.

## Features

- **Three views.** Click the orb to see six quota rings. Click the middle third of the strip to open the dashboard or either outer third to return to the orb. The dashboard arrow returns to the strip and × returns to the orb. Both expanded views stay open when you click another app.
- **Moving and docking.** Drag the orb, strip or dashboard title bar to move it. Drag any view to a screen edge to tuck it away. Hover over the exposed edge to reveal it. Move the pointer away to tuck it back in, or drag it away from the edge to undock.
- **Size and appearance.** The orb stays at 92×92 logical pixels. Drag either side to change the shared width of the strip and dashboard. Drag the dashboard’s bottom edge or corners to change its height. The minimum sizes are 688×92 and 688×500. Your sizes persist across restarts. Right-click any view to sync now, open sync settings, choose a time zone, switch themes or quit.
- **Quotas and accounts.** See usage windows, reset times, plan details, and the number of Codex quota reset cards when reported by the service. Switch the view between your current and historical accounts. The Claude Code tab is reserved for future integration.
- **Usage history and project snapshots.** Browse local token records, an activity heatmap, estimated API-equivalent costs, and project activity by local folder.
- **Sync and desktop settings.** Sync manually, on a schedule, or on app launch. Configure launch at Windows sign-in, dashboard pinning, and light or dark mode.

### Display and sync in v2.0.0

Views and menus open to the left by default and to the right when space on the left runs out. The strip shows Codex, Antigravity and Claude in that order. Each ring has separate lines for remaining quota and the local reset countdown. Percentages update on sync.

Sync defaults to 15 minutes. Choose 1, 5 or 15 minutes, 1, 3, 6 or 12 hours, or daily. **The impact of frequent syncing on official APIs is uncertain. We recommend an interval of at least 15 minutes.** The app retries once after a timeout or connection failure and displays the last successful quota update. You can also sync manually.

Sync settings use the system time zone by default. Choose a zone such as Beijing for reset times, sync timestamps, history and local daily totals. Official UTC daily aggregates retain their original reporting period.

## iPhone widget

When the iCloud Drive folder exists, each online sync exports account labels, remaining quotas and timestamps to `AgentWidget/agent-usage.json`. In Scriptable, bookmark the folder as `AgentWidget` and use the [widget script](widget/usage-ball-widget.js).

## Screenshots (previous interface)

Usage dashboard (sample data)

![Dashboard showing Codex membership, quotas, and token activity](docs/screenshots/dashboard.png)

Desktop orb (sample data)

![Floating orb displaying the remaining quota percentage](docs/screenshots/orb.png)

Sync settings (sample data)

![Sync interval, sync on launch, and sync status](docs/screenshots/sync-settings.png)

Frames from the water-drop docking and restore animation

![The orb tucks into the screen edge like a water drop and pops out on hover](docs/screenshots/water-drop-docking.png)

Orb close-up

![The orb at its original size, with magnified edges on dark and light backgrounds](docs/screenshots/orb-close-up.png)

## Download

| Platform | Installer | Download |
| --- | --- | --- |
| Windows 10 / 11 (x64) | `Usage-Ball-2.0.0-x64-setup.exe` (NSIS) | [v2.0.0 Release](https://github.com/arklee9007/usage-ball/releases/tag/v2.0.0) · [All releases](https://github.com/arklee9007/usage-ball/releases) |

Windows 10 / 11 64-bit (x64, Intel / AMD) only. No macOS version, and no build for ARM-based Windows (e.g. Snapdragon) either.

## Install

1. Download the `.exe` from the release's **Assets**, double-click it, and accept the Windows administrator prompt.
2. Keep the default installation path or browse to another folder. Setup installs WebView2 if needed. On first install, the wizard asks whether to launch Usage Ball at Windows sign-in.
3. Usage Ball is ready when setup finishes. Launch it from the installer or double-click the **Usage Ball** desktop shortcut.

The installer is unsigned, so Windows SmartScreen may warn about an unknown publisher or block it. Confirm the file came from this repository's release before following the Windows prompt. [Microsoft SmartScreen documentation](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)

## Get started in three steps

1. Open **Usage Ball** and click the orb, then click the middle of the strip to open the dashboard. Use the up arrow to return to the strip or × to return directly to the orb.
2. Select **Codex** or **Antigravity**, sign in to the corresponding local CLI, and click **立即同步** (Sync now).
3. Browse **额度** (Quotas), **消耗历史** (Usage history), and **项目快照** (Project snapshots). Use **同步设置** (Sync settings) to change automatic sync or launch at Windows sign-in.

Session imports and the usage database stay on your machine. Online sync uses existing CLI sign-ins to read official quota information. If an older Codex app-server omits the reset card count, the app can make a read-only request to the official ChatGPT service using the existing sign-in for the same workspace. [Full user guide (Chinese)](docs/usage.md)

## Build from source

Use Windows x64, Git, Node.js with npm (Node 20.19+ or 22.12+), the Rust stable MSVC toolchain, Visual Studio C++ Build Tools with the Windows SDK, and Microsoft Edge WebView2. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#windows)

```powershell
git clone https://github.com/arklee9007/usage-ball.git
cd usage-ball
npm install
npm run tauri -- build
```

Find the Windows x64 NSIS installer in `src-tauri/target/release/bundle/nsis/`. Run `npm run tauri -- dev` for development.

## Versioning

The current version is **2.0.0**. Stable releases use `MAJOR.MINOR.PATCH` for incompatible changes, backward-compatible features, and fixes, respectively. See the [versioning policy](VERSIONING.md) for upgrades and rollbacks and the [changelog](CHANGELOG.md) for release history.

## Contributing

Bug reports, feature requests, and pull requests are welcome. [Contributing guide](CONTRIBUTING.md)

## License

Usage Ball is distributed under the MIT License. © 2026 arklee9007. [Full license](LICENSE)
