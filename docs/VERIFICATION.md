# 真机验收记录

## 环境

- Windows 桌面（1920×1080，已登录交互会话）
- suba v0.3.6 发布包（v0.3.7 仅移除未生效的 `/` 快捷键）
- `@frontendxlab/opencode-computer-use@0.1.5` + `open-computer-use@0.3.5`
- 数据：临时数据目录 + 本地 fixture（`tests/fixtures/feed.xml`，2 条文章）

## 方法

用计算机使用的 MCP 工具驱动真实窗口（JSON-RPC：initialize → get_app_state → click / press_key → get_app_state）：

- 动作工具要求**同一 MCP 会话**先调用 `get_app_state`，否则报 "No app state is available"。
- 点击 Rune 的文本输入要用 `click_method: "app_post"`；默认的 UIA Invoke 不会触发 Rune 的指针聚焦。
- 窗口被其它窗口遮挡时先 `SetWindowPos(HWND_TOPMOST)`，否则截图是空的/点不到。
- 原生保存对话框的按钮是 `Button` 类的 pane，物理坐标点击有效；UIA InvokePattern 不可用。

## 结果

### 搜索（通过）

- 点击命令栏 Edit → 依次按 `o` `n` `e` → `Return`
- AX 断言：
  - 标题 `搜索：one`
  - 计数 `1 篇`
  - 编辑框 `Value: one`
  - 列表仅剩 `Fixture one`

### 导出 OPML（通过）

- 点击侧栏 `导出 OPML…` → 弹出原生保存对话框（窗口标题 `导出 OPML`）
- 点击 `保存(S)` → 生成 `C:\Users\yangzk\Documents\subscriptions.opml`（247 B）
- 内容为合法 OPML，包含：
  `xmlUrl="http://127.0.0.1:8808/feed.xml"`
- 应用底部提示：`已导出到 C:\Users\yangzk\Documents\subscriptions.opml`

### 拖入 OPML（无头通过，真机自动拖拽未成功）

- 无头交互测试：`ui_tests::dropping_an_opml_file_queues_an_import ... ok`
- 用 Explorer + 物理鼠标模拟拖拽时，OLE 拖拽在自动化下没有启动（未出现导入提示）；需要人工从资源管理器拖一次确认。
- 代码上拖放目标挂在根节点，Rune 的投放路由会沿祖先链查找，列表内投放可命中。

### 内联图片（通过，v0.3.8 dev）

- 素材：本地 RSS `content:encoded` 含 `<img src="http://127.0.0.1:8808/image.png">`，图片为 640×360 PNG。
- 真机 AX：选中文章后出现 `图像 ID: image-1-1`（约 498×220），没有“图片加载中/失败”文字。
- 真机截图：正文中显示渐变测试图（`suba image fixture`），上下段落正常排版。
- 端到端测试：`ui_tests::fetches_and_decodes_article_images` 在 CI 中通过（本地 HTTP → 下载 → ImageCache 解码 → 断言 640×360）。
- 异常路径：非图片 Content-Type、超过 6 MB、解码失败都显示“图片加载失败 · 打开原文查看”；小于 64×48 的图片（跟踪像素/分隔线）不占位。

### 启动与同步反馈（通过，v0.3.8 dev）

- 远程地址启动（`SUBA_URL=http://10.255.255.1:7788`）：窗口立即出现，显示“正在连接 …”，并说明远程模式只通过 API 读取、不直接访问数据库。
- 两个源（其中一个响应 4 秒）按 `r`：头部与底部同时显示 `正在同步 2/2 · Slow fixture…`。
- 同步完成后头部变为 `3 篇 · 21:26 同步`，回执在随后的 10 秒自动同步后仍保留。
- 同步期间当前文章、正文与内联图片保持不变。

### MSI 安装包与快捷方式（v0.6.1，CI 真实静默安装/卸载冒烟）

- GitHub Actions `release-dev` / `ci` 在 `windows-latest`（预装 WiX Toolset 3.14）用 `packaging/windows/suba.wxs` + `.github/scripts/package-msi.ps1` 生成 MSI 并加 `.msi.sha256`。
- CI 冒烟步骤（`-SmokeInstall`）真实执行 `msiexec /i ... /qn INSTALLDIR=...` → 断言：
  - 安装文件存在（`suba.exe`、`suba-ui.exe`、`recipes/anthropic-news.json`、`recipes/kimi-news.json`、`presets/ai-labs.json`、`presets/ai-industry.json`）；
  - 已安装 `suba.exe --version` 输出版本号匹配（实测 `suba 0.6.1`）；
  - 当前用户**个人桌面** `Desktop\suba.lnk` 与开始菜单 Programs 根目录 `Programs\suba.lnk` 均存在且 Target 指向安装目录下的 `suba-ui.exe`（不在 Public Desktop，也不在子文件夹）；
  - 再执行 `msiexec /x` 静默卸载，断言二进制与两个快捷方式全部被清理。

### 更多 AI 官方 news 源（v0.6.0，真实站点）

用发布包实测两个新预置（`preset-add ai-labs` / `preset-add ai-industry`）：**17/17 源添加成功，last_error 均为空**。

| 预置 | 来源 | 抓取方式 | 实测条数 |
|---|---|---|---|
| ai-labs | Anthropic News（Claude） | recipe `anthropic-news` | 5 |
| ai-labs | Kimi 资讯 | recipe `kimi-news` | 12 |
| ai-labs | Mistral AI News | RSS `mistral.ai/news/rss` | 101 |
| ai-labs | Qwen 博客 | RSS `qwenlm.github.io/blog/index.xml` | 44 |
| ai-labs | Google AI Blog | RSS | 20 |
| ai-labs | Google Research Blog | RSS | 100 |
| ai-labs | Hugging Face Blog | RSS | 100 |
| ai-labs | Apple Machine Learning Research | RSS | 10 |
| ai-labs | Microsoft Research Blog | RSS | 10 |
| ai-industry | Cohere Blog | recipe `cohere-blog` | 4 |
| ai-industry | Stability AI News | recipe `stability-news` | 20 |
| ai-industry | NVIDIA Blog | RSS | 18 |
| ai-industry | NVIDIA Technical Blog | RSS | 100 |
| ai-industry | Microsoft Azure AI Blog | RSS | 10 |
| ai-industry | AWS Machine Learning Blog | RSS | 20 |
| ai-industry | Together AI Blog | RSS | 100 |
| ai-industry | Ollama Blog | RSS | 64 |

- 原有 `ai-official` 的 OpenAI（1488）、Google DeepMind（100）、DeepSeek（recipe）保持可用。
- 自定义采集验证样例：Anthropic 首条《Updating Claude’s constitution》（2026-12-21）、Kimi 首条《Kimi 发布游戏开发与创意工作解决方案》（2026-12-04）、Cohere 首条 `/blog/the-future-of-work-debate-has-an-evidence-problem`、Stability 首条《Make an audio model yours: Introducing Signature Models》（2026-12-17）。
- 4 个新 recipe 已写入 `recipes/manifest.json` 并带 sha256；CI 测试校验 bundled recipes / presets / manifest 一致性。

### 公众号文章单篇订阅（v0.5.0，真实文章）

- 文章：`https://mp.weixin.qq.com/s/fKaKM2HxsXkFTxJJfubkvw`（MiniMax 稀宇科技）。
- 抓取：微信对裸 `suba/0.4.3` UA 返回 18 KB“环境异常”，对浏览器兼容 UA（末尾仍带 `suba/0.5.0`）返回 3.9 MB 正文页。
- 结果：源 `kind=article`，标题为文章标题，1 条，自动归入「公众号文章」文件夹；作者 `MiniMax`，发布时间 `2026-12-13 08:04 UTC`（原文 16:04 北京时间）；正文 209 词、4 张图片。
- 刷新同一 URL：仍 1 条（去重）。
- 真机 UI：正文与 `图像 ID: image-1-3`（498×498）正常显示，截图 `wechat-ui.png`。
- 限制：只支持单篇文章；账号时间线需要外部 RSS 桥，微信无公开账号 Feed。

### arXiv RSS 空源排查（v0.4.3）

- `https://rss.arxiv.org/rss/cs.SE`：HTTP 200、`application/rss+xml`、892 字节，channel 无 `item`，且 `skipDays` 为 Saturday/Sunday；当天是周日，所以 0 条属于正常。
- `https://blog.arxiv.org/2024/01/31/...`：这是文章页，不是 Feed；`suba add` 自动发现 `https://blog.arxiv.org/feed/`，抓到最新 10 条，但 2024-01-31 的旧文不在最新 10 条内。
- 修复：空源状态增加“并非每天更新（如 arXiv 周末为空）”的说明。

### 正文选择复制与图片排版（v0.4.2）

- 文本选择：在 DeepSeek 正文段落上从 (675,160) 拖到 (1090,160)，`Ctrl+C` 后剪贴板得到该段文字（34 字，实测）。
- 图片排版：去掉固定高度后，表格图 `image-1-2` 为 498×96、图表 `image-1-5` 为 498×342（此前固定 220 高、左右留白）；截图 `layout-selection.png`。
- 加载失败/加载中状态、4 张上限与点击打开原文保持不变。

### 侧栏入口可见性（v0.4.1）

- 问题：源较多时，侧栏底部的「订阅市场… / 导出 OPML…」被推到窗口外（v0.4.0 用户截图复现）。
- 修复：源列表独立滚动，入口固定在底部；新增 `m` 直接打开市场。
- 真机：12 个源时入口位于 y=727/744（窗口内可见），按 `m` 打开市场并显示 4 个预置；截图 `suba-marketfix.png`。
- 自动化：`ui_tests::market_entry_stays_visible_with_many_feeds` 用 48 个源断言入口仍在 760pt 窗口内。

### 全文抓取与订阅市场（v0.4.0 dev，真实站点）

- 预置 API：`GET /api/v1/presets` 返回 4 个包；`POST /api/v1/presets/ai-official` 3 源全部成功（2.7s），`cn-reading` 4 源全部成功（2.9s）。
- DeepSeek：`POST /presets/ai-official` 后生成 `kind=recipe, recipe=deepseek-news`，抓到 4 条官方动态；无 `last_error`。
- 全文抓取（真实站点）：
  - DeepSeek-V4 预览文章：摘要 4 词 → 正文 209 词，含正文图片；
  - Aeon `The vindication of Ernst Mach?`：摘要 29 词 → 正文 3438 词，含正文图片；
  - 同一篇重复请求由本地缓存直接返回。
- 提取器规则：优先 `article` / `[class*=dropcap|prose|article-body|post-content|entry-content|markdown-body]` / `[role=main]` / `main`；剔除 nav/header/footer/aside，保留段落、小标题、引用、列表与最多 6 张图片。
- 失败路径：摘要 < 400 字且无可读容器时返回“未能从原文页面提取正文…可以先按 o 在浏览器打开”，不写入空内容。
- 真机 UI（v0.4.0 dev）：
  - 侧栏「订阅市场…」打开预置面板，4 个包、每个源都有「添加」，整包有「添加全部」；
  - 点击 AI 官方动态「添加全部」后侧栏出现 DeepSeek / OpenAI / DeepMind 三个源，底部回执 `已添加 3 个源`；
  - 选中 DeepSeek-V4 文章，阅读区自动从 4 词摘要替换为完整正文（段落 + 表格/图表），状态栏先显示“正在抓取全文…”；
  - 全文正文里的图片随后加载为 `图像` 节点（修复了“全文替换后不触发图片加载”的问题）；
  - 临时截图：`fulltext-ui.png`、`market-ui.png`（本机验收目录）。

### 真实站点抽样（v0.3.8 / v0.3.9，10 源 + 3 个 recipe）

数据目录为临时目录，服务端走本地代理；每源记录订阅、刷新、`last_error` 与正文图片。

| 源 | 方式 | 结果 | 条目 | 含图片 | 备注 |
|---|---|---|---|---|---|
| 少数派 | RSS | 成功 | 10 | 0 | 正文无 `<img>` |
| Hacker News | 站点（自动发现） | 成功 | 30 | 0 | 自动发现到 /rss |
| V2EX | 站点（自动发现） | 成功 | 50 | 14 | 自动发现到技术节点 RSS |
| Cointelegraph | RSS | 成功 | 30 | 30 | 真机图片渲染通过 |
| CoinDesk | RSS | 订阅成功 | 25 | 0 | 刷新被上游限流（HTTP 429） |
| Decrypt | RSS | 成功 | 37 | 0 | |
| FT | RSS | 成功 | 11 | 0 | |
| The Economist | RSS | 成功 | 300 | 0 | |
| 阮一峰 | Atom | 成功 | 3 | 3 | |
| GitHub Trending | 站点 | 失败（预期） | - | - | 返回可读错误“没有找到可订阅的 Feed；可以安装 recipe 后重试” |
| GitHub Search | recipe | 成功 | 30 | - | 0.3.9 起无需 `--recipe` 也自动命中 |
| HN 首页 | recipe | 成功 | 30 | - | |
| V2EX 首页 | recipe | 成功 | 30 | - | |

- 汇总：12 个订阅源、586 条文章、47 条正文含图片。
- 真机 UI：Cointelegraph 文章正文出现 `图像 ID: image-56-0`（498×220），截图中可见真实配图。
- CoinDesk 刷新失败后：源行显示红色 `!`，底部显示 `源错误：... 429 Too Many Requests`；头部仍显示上次成功同步的 `25 篇 · 22:26`。

#### 抽样中发现并修复（v0.3.9）

1. **刷新失败不留痕**：`refresh_feed` 直接返回错误，未写 `last_error`，侧栏永远不会出现 `!`，指标也无法统计。现在失败会记录完整原因，`last_fetch` 只保留成功时间。
2. **JSON API 被误判为 Feed**：GitHub Search 这类 `items` 数组被 `probe` 当成 JSONFeed，导致“parse feed document”，即使装了 recipe 也用不上。现在只认 JSONFeed 标记，JSON API 会走匹配的 recipe。
3. **自带 recipe 不生效**：安装包 `recipes/*.json` 原先只随包分发，数据目录为空时离线不可用。现在首次启动会把缺失的 recipe 复制到数据目录，且不覆盖用户已安装/修改的版本。

### 之前：真实交互（v0.3.8 发布包）

- **拖入 OPML**：从资源管理器把 `tests/fixtures/sample.opml` 拖进窗口，侧栏出现 `Fixture feeds / Fixture feed`，底部提示 `已导入 1 个订阅`。
  - 测试注意：本机 agent 以 High 完整性运行，Windows 禁止 Medium 的 Explorer 向 High 窗口拖放；测试时用 `/separate` 启动了一个同完整性 Explorer。普通用户（Medium→Medium）不受影响。
- **j / k**：连续按 `j` 12 次，未读数从 27 降到 15，列表从 `滚动测试 24` 滚动到 `滚动测试 15`，选中项自动标记已读。
- **滚轮**：列表滚轮可滚动（首项从 `滚动测试 15` 变为 `滚动测试 30`）；阅读区长文滚轮从第 1 段滚到第 9 段，底部 `正文结尾` 可见。
- **剪贴板订阅**：复制 `http://127.0.0.1:8808/feed2.xml` 后按 `a`，侧栏出现 `Clipboard fixture`，底部提示 `已订阅 Clipboard fixture`。
- **打开原文**：按 `o` 后 Chrome 前台标题为 `suba browser test`（fixture 页面），关闭标签后回到用户原标签页。

## 发现并修复

1. `/` 聚焦命令栏在真实窗口不生效：
   - `Tx::focus("command")` 作用在外层 group，未命中内层编辑框；
   - `.autofocus()` 只对**新挂载**字段生效，已挂载字段重新请求无效；
   - v0.3.7 移除该快捷键与提示，避免误导（命令栏点击搜索已验证）。
2. Rune 的 TextInput 在 debug assertions 下会触发 `INPUT_PLAIN_CONTENT` 断言：无头 UI 测试改用 `uitest` profile（关闭 debug asserts）。

## 复现步骤

```powershell
# 1. 启动 fixture、API server、UI（临时数据目录）
# 2. 通过 open-computer-use 的 mcp 子命令发送 JSON-RPC
#    get_app_state -> click(element_index=13, click_method=app_post) -> press_key(o/n/e) -> press_key(Return)
# 3. 再次 get_app_state 断言 "搜索：one" / "1 篇"
```
