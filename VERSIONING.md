# 版本管理

Usage Ball 的正式版本以 `主版本.次版本.修订号`（`MAJOR.MINOR.PATCH`）编号。Git 标签使用 `v` 前缀，例如 `v1.0.1`。[Semantic Versioning 2.0.0](https://semver.org/lang/zh-CN/)

| 版本位 | 何时增加 | 示例 |
| --- | --- | --- |
| 主版本 | 引入不兼容的变更，例如旧版无法读取的新数据格式 | `1.0.1 → 2.0.0` |
| 次版本 | 新增向后兼容的功能 | `1.0.1 → 1.1.0` |
| 修订号 | 修复问题或改善现有行为，同时保持兼容 | `1.0.1 → 1.0.2` |

每个正式版本在 GitHub 上对应独立的标签和 Release，附该版本的 Windows x64 安装包与变更说明。正式 Release 及对应安装包永久保留，供用户下载旧版和回退。已发布的正式版本保持原样，后续修订使用新版本号。首版 `1.0.0` 的变更记录在更新日志中，GitHub 的正式下载从 `v1.0.1` 开始。[GitHub Releases](https://github.com/arklee9007/usage-ball/releases) · [更新日志](CHANGELOG.md)

## 升级

1. 右键小球并选择 **退出**。
2. 在 GitHub Releases 下载目标版本的 Windows x64 安装包，运行安装向导。
3. 安装程序覆盖本机旧版应用。完成后启动 Usage Ball，确认同步和开机启动设置。

## 回退

1. 退出 Usage Ball。如需保留当前用量及设置，先备份 `%LOCALAPPDATA%\Usage Ball Data`。
2. 在 GitHub Releases 打开要回退的旧版本，从 **Assets** 下载其 Windows x64 安装包。
3. 运行旧版安装包重新安装。如果安装向导要求移除较新的版本，先从 Windows 的 **已安装的应用** 卸载 Usage Ball，再运行旧版安装包。
