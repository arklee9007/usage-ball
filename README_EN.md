# Usage Ball

[中文 README](README.md)

Usage Ball is a floating Windows desktop widget for checking remaining quota, token usage, and project activity in Codex and Antigravity CLI.

## Features

- **Low quota alert (v2.2.1).** The desktop ball, dashboard bars and widget show red only when 0% to 1% remains, inclusive.
- **Three display stages.**
  1. **Stage 1 · Orb (92×92):** Shows the primary remaining quota percentage for the active agent. Click to expand into the capsule.
  2. **Stage 2 · Six-ring capsule (688×92):** Displays short and weekly quota rings plus local reset countdowns for Codex (green rings), Antigravity, and Claude. Click the middle area to open the dashboard, or either end to return to the orb.
  3. **Stage 3 · Full dashboard (688×500+):** Browse quotas, usage history, project snapshots, and sync settings. Click the up arrow to return to the strip or × to return to the orb. Both expanded views stay open when you click another app.
- **New brand logo & wordmark (v2.2.1).** Deep-purple ocean glass sphere with a disconnected light-violet outer ring and a frameless transparent desktop/taskbar icon. The in-app `UsageBall` wordmark uses a light-weight font at 100% opacity with theme-aware gradients and fixed `g` descender clipping.
- **Unified three-card dashboard body (v2.2.1).** Keeps the top ring section unchanged while unifying the content below into three cards: Membership (plan + expiry), Quotas & Usage (with weekly tokens merged into the usage row, duplicate cards removed, per-model API-equivalent cost estimation, and concise hover tooltips), and Token Activity Heatmap.
- **Manual expiry / renewal editing (v2.2.1).** Edit fixed expiration dates or monthly auto-advancing renewal days in Sync settings when the API does not provide an expiry date, with fixed clipping on the "账号到期 / 续费" section heading.
- **Glass opacity slider & presets (v2.1.0).** Adjust background opacity continuously from **40% to 100%** or use the **40 / 60 / 80 / 100** quick presets in the dashboard header. Preferences persist locally.
- **Dual Antigravity profiles & Terminal/Desktop badges (v2.1.0).** Manage both CLI (`终端` / Terminal) and desktop (`桌面` / Desktop) logins side by side with clear badges in the membership card and account picker. Syncing refreshes both profiles while preserving your selected account.
- **Stutter-free rendering (v2.1.0).** Unified single-layer rounded-rect fill and rim eliminate interior alpha seams and frame stutter during stage transitions and window resizing.
- **Moving & edge docking.** Drag the orb, capsule, or dashboard title bar to move it. The orb docks to any screen edge or corner; the capsule and dashboard dock to top/bottom edges as a slim bar that pops out on hover (can be toggled via right-click menu or Sync settings).
- **Email privacy eye toggle.** Toggle full email visibility in the membership card (masking keeps only the last 4 characters) across both Codex and Antigravity account views and lists.
- **Quick time zone cycle & context menu.** Right-click any stage to sync now, open sync settings, toggle stage 2/3 docking, cycle time zones (System, Beijing, Tokyo, New York, Los Angeles, London), switch light/dark themes, or quit. Sync settings also support UTC. Reset times, sync timestamps, history, and local daily totals update together.
- **Quotas, usage history & project snapshots.** Inspect usage windows, reset times, plan details, Codex quota reset card counts, local token logs, a 21-day activity heatmap, estimated API-equivalent costs, and per-folder project activity.
- **Sync & startup options.** Sync defaults to every 15 minutes (1, 5, 15 min, 1, 3, 6, 12 hours, or daily) with automatic timeout retry, sync on launch, Windows sign-in autostart, and window pinning. **The impact of frequent syncing on official APIs is uncertain. We recommend an interval of at least 15 minutes.**

## iPhone widget

When the iCloud Drive folder exists, each online sync exports account labels, remaining quotas (with green Codex rings), and timestamps to `AgentWidget/agent-usage.json`. In Scriptable, bookmark the folder as `AgentWidget` and use the [widget script](widget/usage-ball-widget.js).

## Screenshots (v2.2.1)

### Stage 1 · Floating Orb

![Stage 1 floating orb displaying remaining quota percentage](docs/screenshots/stage1-ball.png)

### Stage 2 · Six-Ring Capsule

![Stage 2 six-ring capsule showing Codex, Antigravity, and Claude quotas and countdowns](docs/screenshots/stage2-capsule.png)

### Stage 3 · Full Dashboard (Dark & Light)

![Stage 3 dashboard in dark mode showing Antigravity dual badges and opacity slider](docs/screenshots/stage3-panel-dark.png)

![Stage 3 dashboard in light mode showing Codex quotas, reset count, and token activity](docs/screenshots/stage3-panel-light.png)

### Glass Opacity Comparison (40% vs 100%)

![Glass opacity 40% frosted vs 100% solid comparison](docs/screenshots/opacity-40-vs-100.png)

### Dual Account Terminal & Desktop Badges

![Membership card and account picker showing Terminal and Desktop badges and email eye toggle](docs/screenshots/dual-badges.png)

## Download

| Platform | Installer | Download |
| --- | --- | --- |
| Windows 10 / 11 (x64) | `Usage-Ball-2.2.1-x64-setup.exe` (NSIS) | [v2.2.1 Release](https://github.com/arklee9007/usage-ball/releases/tag/v2.2.1) · [All releases](https://github.com/arklee9007/usage-ball/releases) |

Windows 10 / 11 64-bit (x64, Intel / AMD) only. No macOS version, and no build for ARM-based Windows (e.g. Snapdragon) either.

## Install

1. Download `Usage-Ball-2.2.1-x64-setup.exe` from the release's **Assets**, double-click it, and accept the Windows administrator prompt.
2. Keep the default installation path or browse to another folder. Setup installs WebView2 if needed. On first install, the wizard asks whether to launch Usage Ball at Windows sign-in.
3. Usage Ball is ready when setup finishes. Launch it from the installer or double-click the **Usage Ball** desktop shortcut.

The installer is unsigned, so Windows SmartScreen may warn about an unknown publisher or block it. Confirm the file came from this repository's release before following the Windows prompt. [Microsoft SmartScreen documentation](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)

## Get started in three steps

1. Open **Usage Ball** and click the orb to expand the capsule, then click the middle of the strip to open the dashboard. Use the up arrow to return to the strip or × to return directly to the orb.
2. Select **Codex** or **Antigravity**, sign in to the corresponding local CLI (or Antigravity terminal/desktop profile), and click **立即同步** (Sync now).
3. Browse **额度** (Quotas), **消耗历史** (Usage history), and **项目快照** (Project snapshots). Adjust **opacity (40%–100%)** at the top, click the eye icon to mask/unmask your email, or right-click to cycle time zones, themes, and docking.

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

The current version is **2.2.1**. Stable releases use `MAJOR.MINOR.PATCH` for incompatible changes, backward-compatible features, and fixes, respectively. See the [versioning policy](VERSIONING.md) for upgrades and rollbacks and the [changelog](CHANGELOG.md) for release history.

## Contributing

Bug reports, feature requests, and pull requests are welcome. [Contributing guide](CONTRIBUTING.md)

## License

Usage Ball is distributed under the MIT License. © 2026 arklee9007. [Full license](LICENSE)
