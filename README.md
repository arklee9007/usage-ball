# Usage Ball 用量悬浮球

[English README](README_EN.md)

Usage Ball 是 Windows 上的 Tauri 悬浮球。它汇总本机 Codex 和反重力（Antigravity CLI）的额度、Token 消耗和项目路径。Claude Code 当前为未登录占位。

![Usage Ball 用量面板，使用演示数据](docs/用量面板.png)

## 下载与安装

1. 前往 [GitHub Releases](https://github.com/arklee9007/usage-ball/releases)，下载 [Windows x64 安装包 · Batch 2](https://github.com/arklee9007/usage-ball/releases/download/v1.0.1-batch2/Usage-Ball-1.0.1-x64-batch2-setup.exe)。
2. 运行安装包，完成安装后从桌面的 **Usage Ball** 快捷方式启动。安装程序需要管理员权限，并会在系统缺少 WebView2 时安装运行时。
3. 已有版本可先从小球右键菜单退出，再运行安装包覆盖升级。用量数据库位于 `%LOCALAPPDATA%\Usage Ball Data\usage-v1.sqlite3`。自动化部署可使用参数 `/S /UPDATE`，首次安装需要开机自启时可另加 `/AUTOSTART`。

## 日常使用

- 单击小球展开或收起面板。拖到屏幕工作区边缘可缩成一条窄边，单击窄边恢复小球。
- 在标题栏或小球右键菜单中点 **立即同步**。在 **同步设置** 中选择每 1、3、6、12 或 24 小时同步，并设置是否启动时同步。
- Codex 和反重力的 **查看账号** 支持浏览本机账号记录。历史账号显示缓存额度及上次同步时间。要更新当前登录账号，请在对应客户端切换后再同步。
- **项目快照** 从会话工作目录收录项目，也可填入现有文件夹的完整路径手动添加。图钉控制面板置顶。

详情见[使用说明](docs/使用说明.md)。

## 从源代码构建

使用 Windows x64、Node.js 20.19+ 或 22.12+、Rust stable MSVC、Visual Studio C++ Build Tools 和 WebView2。

```powershell
npm ci
npm run tauri -- dev
npm run tauri -- build
```

NSIS 安装包生成于 `src-tauri/target/release/bundle/nsis/`。测试可运行 `cargo test --manifest-path src-tauri/Cargo.toml`。

## 数据与授权

会话导入和用量数据库都在本机。联网同步读取官方服务返回的额度，并在可用时用现有 CLI 登录验证账号。对于旧版 Codex RPC 缺少重置卡次数的情况，程序可用同一工作区的现有会话向 ChatGPT 官方服务发起只读请求。

[MIT License](LICENSE) © 2026 arklee9007
