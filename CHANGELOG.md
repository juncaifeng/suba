# Changelog

## v0.3.8 — 2026-12-12

- **同步反馈**：列表头部显示 `N 篇 · HH:MM 同步`；手动刷新提示 `刷新完成：+N 条`（失败源计数）。
- **自动更新**：UI 每 10 秒静默拉取本地 API，后台调度采集到的新文章无需手动刷新即可出现。
- **空订阅状态**：选中 0 篇文章的源时，显示源名、上次抓取时间、源错误与下一步提示，不再显示全局欢迎页。
- 说明：正文目前按纯文本渲染，图片不显示；可按 `o` 打开原文查看图片。

## v0.3.7 — 2026-12-12

- 移除 `/` 聚焦命令栏的快捷键：真实窗口验证未生效（点击命令栏搜索已验证），避免误导。
- 命令栏、搜索、拖入 OPML、导出 OPML 保持不变。

## v0.3.6 — 2026-12-12

- 桌面端 **导出 OPML**：侧栏按钮打开原生保存对话框，默认 `subscriptions.opml`，写盘后提示路径。
- 新增 `tests/fixtures/sample.opml`，用于真机拖入导入验收。
- 依赖启用 `native-file-dialog`（Windows 用 IFileDialog）。

## v0.3.5 — 2026-12-12

- `/` 直接聚焦顶部命令栏（搜索 / 订阅），底部提示与帮助同步。
- 依赖锁文件与版本号同步到 0.3.5。

## v0.3.4 — 2026-12-12

- 桌面端支持**拖入 .opml 文件导入订阅**（也接受 .xml），导入后刷新列表并显示数量。
- 空状态与帮助说明拖入导入；导入失败写入 `ui.log` 并显示原因。

## v0.3.3 — 2026-12-12

- 重新订阅同一 URL（未显式给标题）不再把已有订阅名覆盖成主机名；显式标题仍然优先。
- 真机验证：命令栏输入 `one` 回车 → `搜索：one` / `1 篇` / 仅剩 Fixture one；剪贴板订阅返回 `已订阅 ...` 并回到全部文章。
- 发布脚本继续校验 exe 版本资源。

## v0.3.2 — 2026-12-12

- 订阅源错误可见：侧栏源名后显示红色 `!`，选中后底部显示 `源错误：...`。
- 真机验证（待补）：命令栏输入/回车搜索。

## v0.3.1 — 2026-12-12

- `suba-ui.exe` 带应用图标与版本信息（ProductName / FileDescription / 版本号）。
- 阅读区原文链接可直接点击打开；命令栏补充无障碍名称。
- `smoke` 增加搜索断言；`snapshot` 改用快速 `snapshot` profile（禁用 debug assert，仍启用 tooling）。
- 真机验证：v0.2.1 发布包在 Windows 上启动、渲染、UIA 可读，点击未读文章后未读数 5 → 4。

## v0.3.0 — 2026-12-12

- 桌面端顶部命令栏：一个输入框同时承担“搜索文章”和“粘贴链接订阅”，回车执行，Esc 退出搜索。
- 搜索走 `/api/v1/search`（标题/摘要/正文），结果列表支持 `j/k`、已读与星标。
- 列表与侧栏行增加 hover 反馈，所有可点击行使用手型指针。
- 搜索无结果时给出可操作的空状态。
- `snapshot` 改为 release + tooling 渲染：`TextInput` 在 debug 工具链下会触发 Rune 的 debug_assert。

## v0.2.1 — 2026-12-12

- 发布包附带 `THIRD_PARTY_NOTICES.md`（Rune / Inter / SQLite 等许可说明）。
- 新增 `smoke` workflow：在 Windows runner 上对真实站点（HN / 阮一峰 / 少数派）做订阅与抓取冒烟。
- README：发布包优先的快速开始、SmartScreen 说明；UI 底部不再显示版本号（帮助页显示）。

## v0.2.0 — 2026-12-12

### 新增

- 桌面 UI：按 `a` 从剪贴板订阅；`o` 打开原文；`x x` 删除订阅；`A` 全部已读；`?` 快捷键帮助。
- 桌面 UI：列表键盘导航自动滚动、阅读区随文章切换回到顶部、刷新/加载状态。
- 桌面 UI：远程模式（`SUBA_URL`）与本地同进程 API 两种运行方式。
- 桌面 UI：侧栏按文件夹分组；`u` 只看未读；`t` 切换深色/浅色；`ui.log` 记录启动与订阅错误。
- 桌面 UI：正文按窗口宽度换行、单行标签截断、列表选中项自动滚动。
- 订阅标题回填：从裸 URL 发现的源在首次抓取后采用站点自己的标题。
- CLI：`suba ui` 启动桌面端；`suba folder list|add|rm`；`suba mv`；`suba readall`。
- API 测试：健康检查免鉴权、`/feeds` 需要 Bearer token。

### 改进

- 空状态与错误提示改成可操作文案；侧栏显示版本与快捷键提示。
- 刷新只刷新当前选中的源（未选源时刷新全部）。

## v0.1.0 — 2026-12-11

首个可运行版本：

- `suba-core`：SQLite（WAL）、RSS/Atom/JSON Feed、OPML 导入导出、声明式 recipe、市场、调度。
- `suba-api`：`/api/v1` + Bearer token + SSE。
- `suba-cli`：serve/add/feeds/ls/read/search/refresh/import/export/market/stats/doctor。
- `suba-ui`：Rune 三栏阅读器（Windows x64）。
- GitHub Actions：`ci`、`dev` 滚动预发布、`v*.*.*` 正式 Release、`snapshot`（headless 截图）。
- `Cargo.lock` 入库，发布构建可复现。
