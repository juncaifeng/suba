# Changelog

## v0.6.1 — 2026-12-23

- **新增 MSI 安装包**：GitHub Actions 使用 WiX 3.11 同时产出 `.msi`（与 `.zip` 便携包并存）。
  - 开始菜单快捷方式 `suba.lnk` 直接放在当前用户的“程序”根目录（不在子文件夹里，搜索 `suba` 立即可见）。
  - 桌面快捷方式放在当前用户的**个人桌面**（指向 `suba-ui.exe`，带 suba 图标），不写公共桌面。
  - 自动把安装目录加入系统 `PATH`（`suba` CLI 新终端直接可用），在“应用和功能 / 设置”里有标准卸载项，卸载时清理快捷方式与安装目录。
  - CI 每次构建都对 MSI 做真实静默安装 → 校验文件/CLI 版本/快捷方式目标 → 静默卸载 → 校验清理干净 的冒烟测试；正式版 MSI 带构建来源 provenance 与 `.sha256`。

## v0.6.0 — 2026-12-23

- **新增预置「AI 实验室官方动态（扩展）」`ai-labs`**：Anthropic News（Claude）、Kimi 资讯、Mistral AI、Qwen 博客、Google AI Blog、Google Research Blog、Hugging Face Blog、Apple Machine Learning Research、Microsoft Research Blog。
- **新增预置「AI 工程与产业动态」`ai-industry`**：Cohere Blog、Stability AI News、NVIDIA Blog、NVIDIA Technical Blog、Microsoft Azure AI Blog、AWS Machine Learning Blog、Together AI Blog、Ollama Blog。
- **新增 4 个自定义采集 recipe**：`anthropic-news`、`kimi-news`、`cohere-blog`、`stability-news`，随包安装并写入 `recipes/manifest.json`（sha256 校验）。
- 真实验证：新增两个预置 17/17 源订阅成功、无 `last_error`；Claude 5 条、Kimi 12 条、Cohere 4 条、Stability 20 条；15 个新 RSS 源各 10–100 条（OpenAI 1488 条沿用原预置）。

## v0.5.1 — 2026-12-15

- **公众号文章导入更好用**：链接导入的文章默认归入「公众号文章」文件夹，回执显示“已导入文章：标题”，CLI 输出标记 `[article]`。
- 空状态与帮助里明确提示：公众号文章链接可以直接粘贴回车导入。
- 账号级订阅仍不支持（微信无公开 Feed），本次只优化单篇导入。

## v0.5.0 — 2026-12-14

- **公众号文章单篇订阅**：`https://mp.weixin.qq.com/s/...` 可以直接 `add`，保存标题、公众号名、发布时间、正文与图片；每篇文章一个源，刷新按 URL 去重。
  - 文章页使用浏览器兼容 UA 抓取（仍然标识 suba），避免微信返回“环境异常”验证页。
  - 账号级时间线仍需外部 RSS 桥（RSSHub / wechat2rss 等）；微信没有公开的账号 Feed。
- **非 RSS 文章链接**：文章页不再被判成失败订阅，作为单篇完整文档保存。
- **时间与排版**：发布时间按本地时区显示；单篇文章的标题不再在正文上方重复一次。

## v0.4.3 — 2026-12-13

- **空源提示**：源返回 0 条且没有错误时，空状态会说明“有些源并非每天更新（例如 arXiv RSS 只在工作日发布）”，避免误以为抓取失败。
- 文章页地址不是 Feed：`suba add <文章页>` 会订阅该站点的 Feed；若文章不在最新 N 条内，需要直接打开原文。

## v0.4.2 — 2026-12-13

- **正文可选中复制**：文章标题、正文段落、链接都可拖选，`Ctrl+C` 复制；`selection_group` 支持跨段落选择。
- **图片按原始比例排版**：去掉固定 220pt 高度与居中留白，表格/图表按正文宽度等比展示（实测 498×96 的表格图、498×342 的图表）。
- 仍然保留加载中/失败状态与 4 张图片上限。

## v0.4.1 — 2026-12-13

- **修复订阅市场入口被挤出窗口**：订阅源较多时，侧栏底部「订阅市场… / 导出 OPML…」会落到窗口外；现在源列表独立滚动，入口固定在底部。
- **新增 `m` 快捷键**：任何时候按 `m` 直接打开订阅市场。

## v0.4.0 — 2026-12-13

- **全文抓取**：摘要型 RSS（如 Aeon「Read on Aeon」）现在会抓取原文并缓存正文；阅读时自动触发，状态栏显示“正在抓取全文…”，失败提示按 `o` 打开原文；`f` 可手动重试，`suba fulltext <id>` 供脚本使用。
- **订阅市场**：安装包内置 4 个预置订阅包（AI 官方动态 / 中文深度阅读 / 加密媒体日报 / 工程与技术），侧栏「订阅市场…」可逐个源或整包添加；CLI 为 `suba presets` / `suba preset-add <id>`。
- **DeepSeek 官方动态 recipe**：`www.deepseek.com/news` 用 CSS 选择器采集，随包安装，无需市场联网。
- 全文抓取只用于个人离线阅读，正文仍保留原文链接。

## v0.3.9 — 2026-12-12

- **修复刷新失败不留痕**：抓取失败现在写入该源的 `last_error`（含上游状态/原因），侧栏显示 `!`；`last_fetch` 保持上次成功时间，不再把失败当成同步成功。
- **修复自带 recipe 未生效**：安装包 `recipes/*.json` 会在首次启动时复制到数据目录（不覆盖已安装/已修改的 recipe），离线也能直接 `suba add <站点> --recipe <id>`。
- **修复 JSON API 被误判为 Feed**：只有真正的 JSONFeed 才按 Feed 解析；GitHub Search 等 JSON API 现在会自动使用匹配的 recipe（不需要 `--recipe`）。
- **真实站点抽样**：10 个真实源中 9 个订阅成功；无 RSS 的 GitHub Trending 返回可读错误；3 个 recipe 源（HN / V2EX / GitHub Search）抓取成功。CoinDesk 刷新被上游限流（HTTP 429/500），现在会正确标记到源上。

## v0.3.8 — 2026-12-12

- **启动可见**：窗口先出现，显示“正在启动本地服务… → 正在读取订阅与文章…”；失败时给出原因与下一步，不再白屏等待。
- **同步进度**：手动同步逐个源显示 `正在同步 2/5 · 源名…`，结束后回执 `同步完成：N 个源，+M 条`（失败源计数）；回执不再被 10 秒自动同步清掉。
- **远程连接**：`SUBA_URL` 指向远程 API 时先做健康检查，状态显示“正在连接 …”，失败提示检查 URL / TOKEN。
- **状态栏**：列表头部显示 `N 篇 · HH:MM 同步`；同步进行中在头部和底部同时展示当前步骤。
- **自动更新**：UI 每 10 秒静默拉取本地 API，后台调度采集到的新文章无需手动刷新即可出现；同步时保留当前选中的文章。
- **空订阅状态**：选中 0 篇文章的源时，显示源名、上次抓取时间、源错误与下一步提示，不再显示全局欢迎页。
- **正文图片**：解析文章 HTML 中的 `<img>`，每篇最多内联 4 张（>6 MB 或 <48px 的图标跳过）；显示“图片加载中…”，失败提示打开原文。图片按 720pt 宽度解码并随文章切换释放。
- 设计原则写入 `docs/PRODUCT.md`：用户能等，但必须知道在等什么、为什么等、还要多久。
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
