# Usage Ball 用量悬浮球

[English README](README_EN.md)

Usage Ball 是一款 Windows 桌面悬浮球，可随时查看 Codex 和反重力（Antigravity CLI）的剩余额度、Token 消耗和项目活动。

## 功能

- **三档显示**。单击小球打开六圈胶囊。点击胶囊中间三分之一区域打开整板，两端各三分之一区域返回小球。整板右上角的箭头返回胶囊，× 返回小球。点击其他应用时胶囊和整板保持展开。
- **移动与贴边**。拖动小球、胶囊或整板标题栏即可移动。三档均可拖到工作区边缘，悬停在窄条上即可恢复原来的显示档位，移开后自动缩回。拖离边缘可解除吸附。
- **大小与主题**。小球固定为 92×92 逻辑像素。横向拖动胶囊或整板两侧可调整共同宽度，整板还可拖动底边和四角。最小尺寸分别为 688×92 和 688×500，重启后保持上次调整的尺寸。右键菜单依次为立即同步、同步设置、时区设置、深浅模式切换和退出。
- **额度与账号**展示用量窗口、重置时间、会员信息和服务返回的 Codex 额度重置卡次数，可切换查看当前或历史账号。Claude Code 为预留页。
- **消耗历史与项目快照**展示本机 Token 明细、活动热图和 API 等值成本估算，支持按本机目录查看项目活动。
- **同步与桌面设置**支持手动同步、定时同步、启动时同步、Windows 登录后自动启动，以及面板置顶和浅色／深色主题。

### v2.0.0 显示与同步

默认向左展开，左边空间不足时向右展开。胶囊按 Codex、Antigravity、Claude 排列，每圈分两行显示剩余百分比和倒计时。倒计时在本机递减，百分比在同步时更新。

同步间隔默认 15 分钟，可选 1、5、15 分钟，1、3、6、12 小时或每天。**太频繁同步对官方接口的影响不确定，建议同步间隔 15 分钟以上。** 同步超时或离线后会自动重试一次，面板会显示上次成功时间。也可随时点击「立即同步」。

在「同步设置」中选择时区，默认跟随系统。选定北京时间等时区后，重置时间、同步时间、历史记录和本机按日统计会一起切换。官方按 UTC 汇总的日数据保留原口径。

## iPhone 小组件

电脑上存在 iCloud Drive 目录时，联网同步结束后会将账号标签、剩余额度和更新时间写入 `AgentWidget/agent-usage.json`。在 Scriptable 中为该目录创建名为 `AgentWidget` 的书签，使用 [小组件脚本](widget/usage-ball-widget.js)。

## 截图（v1.0.1 旧版）

用量面板（演示数据）

![用量面板显示 Codex 会员卡、额度和 Token 活动](docs/screenshots/dashboard.png)

桌面悬浮球（演示数据）

![悬浮球显示剩余额度百分比](docs/screenshots/orb.png)

同步设置（演示数据）

![同步间隔、启动时同步与同步状态](docs/screenshots/sync-settings.png)

水滴贴边与恢复动效抽帧

![水滴形小球吸入屏幕侧边并在悬停时弹出](docs/screenshots/water-drop-docking.png)

小球特写

![小球原始尺寸和深浅背景上的边缘放大](docs/screenshots/orb-close-up.png)

## 下载

| 平台 | 安装包 | 下载 |
| --- | --- | --- |
| Windows 10 / 11（x64） | `Usage-Ball-2.0.0-x64-setup.exe`（NSIS） | [v2.0.0 Release](https://github.com/arklee9007/usage-ball/releases/tag/v2.0.0) · [全部版本](https://github.com/arklee9007/usage-ball/releases) |

仅支持 Windows 10 / 11 64 位（x64，英特尔 / AMD 处理器）。没有 Mac 版，ARM 版 Windows（高通骁龙等）也没有对应的安装包。

## 安装

1. 从 Release 的 **Assets** 下载 `.exe`，双击运行并接受 Windows 管理员权限提示。
2. 安装向导中可保留默认安装路径或浏览选择其他文件夹。系统缺少 WebView2 时，安装程序会安装运行时。首次安装可在提示中选择是否随 Windows 登录启动。
3. 安装完成后即可使用。可通过安装向导启动，也可双击桌面的 **Usage Ball** 快捷方式。

安装包未做代码签名，Windows SmartScreen 可能显示未知发布者或拦截提示。请先确认文件来自本仓库的 Release，再按 Windows 提示操作。[Microsoft SmartScreen 说明](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)

## 三步上手

1. 打开 **Usage Ball**，单击小球展开胶囊，再点胶囊中间展开整板。点整板上箭头退回胶囊，点 × 直接回球。
2. 选择 **Codex** 或 **Antigravity**，确认对应 CLI 已在本机登录，再点 **立即同步**。
3. 查看 **额度**、**消耗历史**和**项目快照**。需要调整自动同步或开机启动时，打开 **同步设置**。

会话导入和用量数据库都在本机。在线同步使用已有的 CLI 登录读取官方额度。旧版 Codex app-server 缺少重置卡次数时，应用可用同一工作区的现有登录向 ChatGPT 官方服务发起只读查询。[完整使用说明](docs/usage.md)

## 从源码构建

准备 Windows x64、Git、Node.js 与 npm（Node 20.19+ 或 22.12+）、Rust stable MSVC 工具链、Visual Studio C++ Build Tools（含 Windows SDK）与 Microsoft Edge WebView2。[Tauri 环境要求](https://v2.tauri.app/start/prerequisites/#windows)

```powershell
git clone https://github.com/arklee9007/usage-ball.git
cd usage-ball
npm install
npm run tauri -- build
```

Windows x64 NSIS 安装包生成于 `src-tauri/target/release/bundle/nsis/`。开发时运行 `npm run tauri -- dev`。

## 版本

当前版本为 **2.0.0**。正式版本使用 `主版本.次版本.修订号`，依次对应不兼容变更、向后兼容的新功能和修复。升级与回退方式见[版本管理](VERSIONING.md)，各版变更见[更新日志](CHANGELOG.md)。

## 贡献

欢迎报告问题、提出功能建议和提交 Pull Request。[贡献指南](CONTRIBUTING.md)

## 许可证

Usage Ball 采用 MIT 许可证。© 2026 arklee9007。[许可证全文](LICENSE)
