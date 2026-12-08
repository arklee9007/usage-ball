# 贡献指南

欢迎通过 Issue 和 Pull Request 改进 Usage Ball。开始前可查看当前版本的行为与已知配置。[使用说明](docs/usage.md) · [更新日志](CHANGELOG.md)

## 报告 Bug

1. 先在 Issues 中搜索类似问题，并确认能否在当前发布版本复现。
2. 新建 Issue 并选用 **Bug report** 模板。填写 Usage Ball 版本、Windows 版本、相关 CLI 版本、复现步骤、预期和实际表现。窗口问题可附显示器数量及缩放比例。
3. 附上最小必要的截图或错误信息。提交前遮盖账号、个人路径、凭据和其他私密数据。[GitHub Issues](https://github.com/arklee9007/usage-ball/issues)

## 提出功能建议

在 Issues 中使用 **Feature request** 模板，描述使用场景、希望实现的行为，以及已有的替代做法。涉及较大的变更时，可以先在 Issue 中讨论范围和验证方式。[新建 Issue](https://github.com/arklee9007/usage-ball/issues/new/choose)

## 开发环境

准备 Windows x64、Git、Node.js 20.19+ 或 22.12+、npm、Rust stable MSVC 工具链、Visual Studio C++ Build Tools（含 Windows SDK）与 WebView2。测试真实的额度同步时，需要本机已安装并登录相应 CLI。[Tauri 环境要求](https://v2.tauri.app/start/prerequisites/#windows)

在仓库根目录执行以下命令。

```powershell
npm ci
npm run tauri -- dev
```

提交前运行与改动相关的检查。

```powershell
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

改动安装或打包逻辑时，再运行 `npm run tauri -- build`，检查生成的 NSIS 安装包。涉及窗口行为时，请记录测试用的 Windows 版本、显示缩放和操作步骤。

## 提交 Pull Request

1. Fork 本仓库，或在有权限的仓库中从最新 `main` 创建主题分支。
2. 将相关代码和文档放在同一 PR 中。适合写入更新日志的用户可见改动记录到 `CHANGELOG.md` 的「未发布」段。
3. 推送主题分支并向 `main` 提交 Pull Request。使用模板描述改动、关联 Issue、列出实际执行的检查。界面改动可附脱敏截图或录屏。
4. 提交前检查暂存文件，排除 API 密钥、登录令牌、私钥、`.env`、本机数据库、会话日志和构建产物。安装包通过 GitHub Releases 分发。
