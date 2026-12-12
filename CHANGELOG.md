# 更新日志

这里记录 Usage Ball 各版本的重要变更。日志采用 Keep a Changelog 格式，版本号遵循项目的语义化版本规则。[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) · [版本管理](VERSIONING.md)

## [未发布]

## [1.1.0] - 2026-12-11

### Added

- 新增六圈胶囊，按 Claude、反重力、Codex 顺序显示当前账号的剩余额度和重置倒计时。无数据时显示横线。
- 收录 iCloud 额度快照导出器和 iOS Scriptable 小组件。读取失败时小组件保留上次有效快照。

### Changed

- 圆球、胶囊与整板共用一个透明窗口。改用原生拖动、SVG 进度环、深浅主题和三色环桌面图标。
- 在整板切换账号或主题，历史账号展示上次同步时间，置顶按钮直接显示状态。

### Fixed

- 账号菜单在后台刷新期间保持展开，选中或点击别处后关闭。

## [1.0.1] - 2026-12-08

### Added

- 会员卡片在 Codex 返回可用重置卡数量时显示「额度重置 X 次」。
- 小球右键菜单可展开或收起面板、立即同步、打开同步设置和退出。
- 面板新增「立即同步」和「同步设置」，支持设定同步间隔和启动时同步。
- Codex 和反重力可切换查看当前登录账号与本机历史账号，历史额度显示上次同步时间。
- 小球可以拖到屏幕工作区边缘收起，吸入和恢复时播放水滴动效。
- 「同步设置」新增 Windows 开机启动开关，覆盖升级保留原有选择。

### Changed

- 小球与面板采用渐变玻璃样式。

### Fixed

- 改善小球边缘抗锯齿与透明过渡。
- 修复小球拖动跟不上光标的问题，拖动小球或面板标题栏时，两者同步移动。

## 1.0.0 - 2026-12-07

### Added

- 首个 Windows 版本，提供桌面悬浮球和可展开的用量面板。
- 支持 Codex 和反重力（Antigravity CLI）双 Agent 用量同步，展示额度、本机 Token 消耗和项目活动。

[未发布]: https://github.com/arklee9007/usage-ball/compare/v1.1.0...main
[1.1.0]: https://github.com/arklee9007/usage-ball/compare/v1.0.1...v1.1.0
[1.0.1]: https://github.com/arklee9007/usage-ball/releases/tag/v1.0.1
