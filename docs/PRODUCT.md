# suba 产品说明

## 一句话

把“我关心的网站”收进一个本地、快速、可自定义的阅读器：订阅、抓取、阅读、导出都归你。

## 用户与场景

| 用户 | 场景 | 成功标准 |
| --- | --- | --- |
| 信息工作者 | 每天扫 10–50 个源，只看未读 | 3 次按键内完成“打开 → 扫标题 → 读正文” |
| 研究者 | 把某个没有 RSS 的站点变成订阅源 | 安装 recipe 后一次添加成功，失败有可读原因 |
| 迁移用户 | 从 Inoreader/Feedly 搬过来 | OPML 导入后分组、未读、原链接都在 |
| 自动化用户 | 用脚本/Agent 操作订阅 | 所有 CLI 命令支持 `--json`，API 有 OpenAPI 风格的稳定路径 |

## 核心流程（验收口径）

### 1. 首次使用

1. 解压 Release，运行 `suba.exe ui`（或直接 `suba-ui.exe`）。
2. 空状态明确告诉用户：复制链接按 `a`，或 `suba import x.opml`。
3. 订阅成功后，侧栏出现源、未读数，列表出现文章。

### 2. 日常阅读

1. `j/k` 移动，列表自动滚动，阅读区自动回到顶部。
2. `Enter` 已读；未读标记即时消失、未读数即时减一。
3. `o` 在浏览器打开原文；`s` 星标；`r` 刷新当前源。
4. `?` 随时查看快捷键。

### 3. 自定义抓取

1. `suba market list` 浏览；`suba market install <id>` 安装（sha256 校验）。
2. `suba add <站点> --recipe <id>`，或直接 `suba add <站点>` 让自动发现命中 recipe。
3. 失败时返回可读错误（选择器未命中、HTTP 状态、超时）。

### 4. 搬迁与备份

1. `suba import subs.opml` 幂等导入，嵌套分组 → 文件夹；桌面端可直接把 .opml 拖进窗口。
2. `suba export subs.opml` 可再导入到其它阅读器。

## 非目标（本期不做）

- 云同步 / 多端实时同步。
- 社交推荐、评论、收藏夹社区。
- 任意 JS 采集脚本（安全边界，后续用沙箱进程）。
- macOS/Linux 安装包（代码可编译，制品先只发 Windows x64）。

## 质量门槛（发布前必须满足）

- [x] `ci` 绿：check + clippy + test（含 API 鉴权、RSS 真实 HTTP 解析、store/OPML/recipe）。
- [x] `dev` 滚动预发布可在 Windows 上构建出 `suba.exe` + `suba-ui.exe`。
- [x] `v*.*.*` tag 产出带 sha256 的 Release。
- [x] `smoke` 确定性端到端：本地 fixture 上 RSS + recipe 市场（sha256）+ OPML 往返 + 已读状态。
- [ ] 真实站点冒烟：GitHub runner 出口访问 HN/少数派/阮一峰被站点或中间层拦截，需在本地网络人工验证。
- [x] 无本地构建依赖；所有制品来自 GitHub Actions。
- [x] UI 视觉验收：headless 截图（`snapshot` workflow）已检查：分组、未读、换行、星标。
- [x] 真机启动/渲染/UIA/点击验收（v0.2.1 发布包，Windows）：窗口 1164×721、39 个 UIA 节点、点击未读文章后未读数 5 → 4。
- [ ] 真机搜索交互（v0.3 命令栏）与滚轮/剪贴板/打开浏览器。
- [ ] 真实站点抽样 10 个，recipe 命中率记录。

## 指标（首版人工观察）

- 冷启动到可交互：目标 < 2s（本地 API + SQLite）。
- 订阅添加成功率：Feed 自动发现 + recipe 命中。
- 刷新失败率：按源统计 `last_error`。
- 崩溃/白屏：0。
