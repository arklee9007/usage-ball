# Usage Ball 用量悬浮球

[English README](README_EN.md)

Usage Ball 是一款 Windows 桌面悬浮球，可随时查看 Codex 和反重力（Antigravity CLI）的剩余额度、Token 消耗和项目活动。

**图文使用教程：[UsageBall 使用教程 v2.2.1（PDF）](docs/usage-ball-tutorial-v2.2.1.pdf)**

## 功能

- **低额度提醒（v2.2.1）**。悬浮球、面板进度条和小组件仅在剩余额度为 0% 至 1%（含两端）时标红。
- **三档显示**。
  1. **一档 · 圆球（92×92）**：展示当前 Agent 的核心剩余额度百分比，单击展开胶囊。
  2. **二档 · 六圈胶囊（688×92）**：按 Codex（绿色进度环）、Antigravity、Claude 顺序显示双周期剩余额度与本地倒计时；点击中间区域打开整板，点击两端返回圆球。
  3. **三档 · 完整面板（688×500 起）**：查看额度、消耗历史、项目快照与同步设置；右上角箭头返回胶囊，× 返回圆球。点击其他应用时胶囊和整板保持展开。
- **全新品牌图标与字标（v2.2.1）**。采用深紫海洋玻璃球搭配断开浅紫外环，桌面与任务栏图标去黑框透明呈现；面板内 `UsageBall` 品牌字采用细字体、100% 不透明与深浅主题自适应渐变，并修复字母 `g` 下半部分裁切问题。
- **面板内容区统一三块（v2.2.1）**。保留顶部圆环区不变，下方内容区统一精简为「会员卡片（套餐与到期）」「额度与用量」「Token 活动热图」三块；本周 Token 并入用量行、移除重复卡片、按模型公开单价估算 API 等值成本，并统一为悬浮短说明。
- **手动到期 / 续费编辑（v2.2.1）**。在「同步设置」中支持为未返回到期时间的账号设置固定到期日或每月自动顺延续费日，同时修复「账号到期 / 续费」标题裁切。
- **玻璃透明度与预设（v2.1.0）**。面板内置透明度滑块（40%–100%）以及 **40 / 60 / 80 / 100** 一键预设，实时调节毛玻璃通透度与模糊质感，偏好自动保存。
- **Antigravity 双账号与终端 / 桌面徽章（v2.1.0）**。支持同时管理终端（CLI）与桌面端登录配置，会员卡与账号选择器显示 `终端` / `桌面` 徽章；同步时会同时刷新两套配置并保留当前选中的账号。
- **流畅动效修复（v2.1.0）**。改用单层圆角矩形填充与描边，消除多档位展开、收起及缩放过程中的透明接缝与卡顿。
- **移动与贴边**。拖动圆球、胶囊或整板标题栏即可移动。圆球支持四边四角吸附；二、三档支持在上下边缘收起为同宽细条，悬停弹出、移开自动缩回，也可在「同步设置」或右键菜单中关闭「吸附」。
- **邮箱隐私开关**。会员卡提供眼睛图标按钮，可一键隐藏或显示完整邮箱（隐藏时仅保留末四位），统一作用于 Codex 和 Antigravity 的账号卡片与列表。
- **快捷时区与右键菜单**。三档共用水滴形右键菜单，支持立即同步、同步设置、二三档吸附开关、时区快捷切换（系统 / 北京 / 东京 / 纽约 / 洛杉矶 / 伦敦）、深浅模式切换和退出；面板「同步设置」另支持选择 UTC。选定时区后，重置时间、同步时间、历史记录和本机按日统计同步切换。
- **额度、消耗历史与项目快照**。展示用量窗口、重置时间、会员信息与 Codex 额度重置卡次数；提供本机 Token 明细、21 天活动热图、API 等值成本估算与按本机目录汇总的项目活动。
- **同步与开机启动**。同步间隔默认 15 分钟（可选 1、5、15 分钟，1、3、6、12 小时或每天），支持超时自动重试、启动时同步、Windows 登录后自动启动以及面板置顶。**太频繁同步对官方接口的影响不确定，建议同步间隔 15 分钟以上。**

## iPhone 小组件

电脑上存在 iCloud Drive 目录时，联网同步结束后会将账号标签、剩余额度（Codex 绿色进度环同步更新）和更新时间写入 `AgentWidget/agent-usage.json`。在 Scriptable 中为该目录创建名为 `AgentWidget` 的书签，使用 [小组件脚本](widget/usage-ball-widget.js)。

## 截图（v2.2.1）

### 一档 · 桌面圆球

![一档桌面悬浮球显示剩余额度百分比](docs/screenshots/stage1-ball.png)

### 二档 · 六圈胶囊

![二档六圈胶囊显示 Codex、Antigravity 与 Claude 剩余额度及倒计时](docs/screenshots/stage2-capsule.png)

### 三档 · 完整面板（深色与浅色主题）

![三档完整面板深色主题展示 Antigravity 双账号徽章与透明度滑块](docs/screenshots/stage3-panel-dark.png)

![三档完整面板浅色主题展示 Codex 额度、重置次数与 Token 活动](docs/screenshots/stage3-panel-light.png)

### 玻璃透明度对比（40% vs 100%）

![玻璃透明度 40% 与 100% 预设效果对比](docs/screenshots/opacity-40-vs-100.png)

### Antigravity 双账号与终端 / 桌面徽章

![会员卡与账号下拉菜单中的终端和桌面徽章及邮箱眼睛开关](docs/screenshots/dual-badges.png)

## 下载

| 平台 | 安装包 | 下载 |
| --- | --- | --- |
| Windows 10 / 11（x64） | `Usage-Ball-2.2.1-x64-setup.exe`（NSIS） | [v2.2.1 Release](https://github.com/arklee9007/usage-ball/releases/tag/v2.2.1) · [全部版本](https://github.com/arklee9007/usage-ball/releases) |

仅支持 Windows 10 / 11 64 位（x64，英特尔 / AMD 处理器）。没有 Mac 版，ARM 版 Windows（高通骁龙等）也没有对应的安装包。

## 安装

1. 从 Release 的 **Assets** 下载 `Usage-Ball-2.2.1-x64-setup.exe`，双击运行并接受 Windows 管理员权限提示。
2. 安装向导中可保留默认安装路径或浏览选择其他文件夹。系统缺少 WebView2 时，安装程序会安装运行时。首次安装可在提示中选择是否随 Windows 登录启动。
3. 安装完成后即可使用。可通过安装向导启动，也可双击桌面的 **Usage Ball** 快捷方式。

安装包未做代码签名，Windows SmartScreen 可能显示未知发布者或拦截提示。请先确认文件来自本仓库的 Release，再按 Windows 提示操作。[Microsoft SmartScreen 说明](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)

## 三步上手

1. 打开 **Usage Ball**，单击圆球展开六圈胶囊，再点胶囊中间展开完整面板。点整板上箭头退回胶囊，点 × 直接回球。
2. 选择 **Codex** 或 **Antigravity**，确认对应 CLI（或 Antigravity 终端 / 桌面端）已在本机登录，再点 **立即同步**。
3. 查看 **额度**、**消耗历史**和**项目快照**。可在面板顶部调节 **透明度（40%–100%）**，点击邮箱旁的眼睛图标切换隐私显示，或右键菜单快速切换时区、主题与贴边吸附。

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

当前版本为 **2.2.1**。正式版本使用 `主版本.次版本.修订号`，依次对应不兼容变更、向后兼容的新功能和修复。升级与回退方式见[版本管理](VERSIONING.md)，各版变更见[更新日志](CHANGELOG.md)。

## 贡献

欢迎报告问题、提出功能建议和提交 Pull Request。[贡献指南](CONTRIBUTING.md)

## 许可证

Usage Ball 采用 MIT 许可证。© 2026 arklee9007。[许可证全文](LICENSE)
