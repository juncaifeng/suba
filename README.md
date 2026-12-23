# suba

订阅采集 + 阅读器。一个 Rust 内核，三种入口：**HTTP API / CLI / Rune 桌面 UI**。

- **OPML**：导入导出，嵌套分组映射为文件夹。
- **Feed**：RSS / Atom / JSON Feed，自动发现（站点 URL → Feed URL）。
- **自定义网页抓取**：声明式 recipe（CSS 选择器 / JSON 路径），带可安装的 recipe 市场。
- **统一 API**：CLI 与 UI 都只是 API 客户端，业务逻辑只在 `suba-core`。
- **本地优先**：SQLite（WAL）+ 本地 HTTP，默认只监听 127.0.0.1，Bearer token 鉴权。

> 本仓库的 CI 与构建全部在 GitHub Actions 上完成，本地不需要（也不应该）跑构建。

<p align="center">
  <img src="docs/assets/ui.png" alt="suba 桌面端：订阅源 / 文章列表 / 阅读区" width="100%">
</p>

<sub>截图由 CI 用 Rune 的 headless 渲染生成（`snapshot` workflow），不是设计稿。</sub>

## 快速开始

### 用安装包（MSI，带桌面和开始菜单图标，推荐）

1. 从 [Releases](https://github.com/juncaifeng/suba/releases) 下载 `suba-v*-windows-x64.msi`（可核对 `.msi.sha256`），双击安装。
2. 安装后桌面有 `suba` 快捷方式，开始菜单直接搜 `suba` 即可启动桌面端（快捷方式指向 `suba-ui.exe`）。
3. 安装目录会自动加入系统 `PATH`，新开终端可直接运行 `suba feeds` / `suba presets` 等 CLI；在 Windows「设置 → 应用 → 安装的应用」里可标准卸载（自动清理快捷方式）。

### 用便携包（zip）

1. 从 [Releases](https://github.com/juncaifeng/suba/releases) 下载 `suba-v*-windows-x64.zip` 并解压。
2. 运行 `suba.exe ui`，或直接双击 `suba-ui.exe`。

> 构建未做代码签名，Windows SmartScreen 可能提示；选择“更多信息 → 仍要运行”。

### 从源码

```bash
cargo run -p suba-cli -- serve          # 默认 127.0.0.1:7788，数据在 ~/.suba
cargo run -p suba-cli -- add https://sspai.com
cargo run -p suba-cli -- feeds
cargo run -p suba-cli -- ls -u
cargo run -p suba-cli -- read 12
```

桌面 UI（Rune，无 Chromium）随 Release 一起分发，运行 `suba ui` 或直接点 `suba-ui.exe`：

- 若本机已有 `suba serve` 在跑，它直接复用；否则在同一进程内启动 API 和采集调度；
- 三栏布局：订阅源 / 文章列表 / 阅读区；
- `a` 从剪贴板订阅（复制站点或 Feed 链接即可，自动发现/匹配 recipe）；
- `j`/`k` 移动（列表自动滚动），`Enter` 已读，`o` 打开原文，`s` 星标，`r` 刷新，`A` 全部已读，`x x` 删除源，`?` 帮助；
- 把 `.opml` 文件拖进窗口即可导入订阅；侧栏“导出 OPML…”用原生保存对话框导出；
- 正文按纯文本排版，可拖选文本并用 `Ctrl+C` 复制；内联显示前 4 张图片，按原始比例铺满正文宽度（加载中/失败都有状态）；更多图片可点原文链接或按 `o` 在浏览器查看；
- 摘要型 RSS（例如 Aeon 的 “Read on Aeon”）会自动抓取原文全文并缓存，状态栏显示进度；`f` 可重试，`suba fulltext <id>` 供脚本使用；
- 公众号文章链接（`https://mp.weixin.qq.com/s/...`）可直接粘贴导入，单篇保存标题、公众号、时间、正文与图片，默认归入「公众号文章」文件夹；账号时间线需外部 RSS 桥；
- 侧栏「订阅市场…」（或按 `m`）提供随包预置订阅（AI 官方动态、AI 实验室官方动态（扩展：Claude / Kimi / Mistral / Qwen 等）、AI 工程与产业动态、中文深度阅读、加密媒体、工程与技术），可只添加需要的源；CLI：`suba presets` / `suba preset-add ai-labs`；
- 全文抓取仅供个人离线阅读，正文始终保留原文链接；
- 远程模式：`SUBA_URL=http://host:7788 SUBA_TOKEN=... suba-ui.exe`。

服务端会把 token 写到 `~/.suba/token`，CLI 与 UI 自动读取；远程连接用：

```bash
SUBA_URL=http://host:7788 SUBA_TOKEN=... suba feeds
```

## 命令

| 命令 | 说明 |
| --- | --- |
| `suba serve [--addr] [--data]` | 启动 API + 后台采集调度 |
| `suba add <url> [--folder] [--recipe]` | 自动发现 Feed 或使用 recipe 抓取 |
| `suba feeds` / `suba ls` / `suba read <id>` | 浏览与阅读 |
| `suba search <q>` | 搜索（标题/摘要/正文） |
| `suba ui` | 启动桌面端（`suba-ui` 与 `suba` 同目录） |
| `suba folder list` / `add <name>` / `rm <id>` | 分组管理 |
| `suba mv <id> <folder>` / `<folder>` 传 `-` | 移动订阅源 / 移出分组 |
| `suba readall [--feed id]` | 整源/全部标记已读 |
| `suba import <file.opml>` / `suba export [file]` | OPML |
| `suba market list` / `install <id>` / `installed` | recipe 市场 |
| `suba discover <url>` | 探测站点可订阅的 Feed / recipe |
| `suba stats` / `suba doctor` | 统计与自检 |

所有命令支持 `--json`，方便脚本和 AI agent。

## 架构

```
apps/cli (clap)  ─┐
                   ├─ suba-client ── HTTP ──┐
apps/ui (Rune)   ─┘                          │
                                             ▼
                                    suba-api (axum)
                                             │
                                    suba-core
                        ┌────────────┬───────┴────────┐
                     store        collectors      scheduler
                   (SQLite)    rss/recipe/market    (tokio)
```

关键约束：

1. **内核不依赖 UI**。`suba-core` 不知道 axum、clap、Rune 的存在。
2. **recipe 是数据，不是代码**。市场安装只写 JSON 文件，没有脚本执行。
3. **API 是唯一契约**。CLI、桌面 UI、未来的 MCP/移动端都走同一套 `/api/v1`。

## 自定义网页抓取（recipe）

```json
{
  "id": "hacker-news",
  "title": "Hacker News",
  "match": ["news.ycombinator.com"],
  "list": { "selector": "tr.athing", "limit": 30 },
  "fields": {
    "title":  { "selector": ".titleline > a", "attr": "text" },
    "link":   { "selector": ".titleline > a", "attr": "href", "abs": true },
    "guid":   { "selector": ".titleline > a", "attr": "href", "abs": true },
    "content":{ "selector": ".titleline", "attr": "text" }
  }
}
```

- HTML 页面：`list.selector` + 每个字段的 `selector` / `attr` / `abs` / `regex`。
- JSON 接口：`list.json_path` + 字段的 `json`（点号路径，支持 `items[0].name`）。
- 市场清单：`recipes/manifest.json`，安装时校验 `sha256`。
- 安装后：`suba add https://example.com --recipe <id>`。

## API

`GET /health` 无需鉴权；其余都在 `/api/v1` 下，需 `Authorization: Bearer <token>`。

```
GET/POST   /feeds            GET/PATCH/DELETE /feeds/{id}
POST       /feeds/{id}/refresh
GET        /items?feed_id=&unread=&starred=&q=&limit=&offset=
GET/PATCH  /items/{id}
GET        /search?q=
GET/POST   /opml
GET        /recipes        DELETE /recipes/{id}
GET        /market?refresh=true
POST       /market/install/{id}
POST       /discover       GET /stats       GET /events (SSE)
```

## Release

| 触发 | 渠道 |
| --- | --- |
| push 到 `main` | 滚动预发布 **dev builds (rolling)**（tag `dev`，每次覆盖） |
| push tag `v0.*.*` | 正式 Release（`suba-<tag>-windows-x64.zip`） |

另有 `smoke`（本地 fixture 端到端）与 `snapshot`（headless 截图）两个手动 workflow。
发布步骤与回滚见 [docs/RELEASING.md](docs/RELEASING.md)。

制品包含 `suba.exe`、可选的 `suba-ui.exe`、`recipes/`、README、LICENSE 与 `.sha256`。

## 常见问题

- **双击没反应 / 白屏**：看 `%USERPROFILE%\.suba\ui.log`；若 7788 已被 `suba serve` 占用，UI 会直接复用。
- **CLI 报 401**：CLI 与服务端的 `SUBA_DATA` 不一致；用同一个数据目录，或显式设置 `SUBA_TOKEN`。
- **SmartScreen 提示**：构建未签名，选择“更多信息 → 仍要运行”。
- **清空数据**：退出程序后删除 `%USERPROFILE%\.suba`。
- **某个站点加不上**：先 `suba discover <url>`；没有 Feed 就安装/编写 recipe。

## 数据与隐私

- 数据目录：`~/.suba`（`SUBA_DATA` 可覆盖）：`suba.db`、`recipes/`、`market/`、`token`。
- 默认只绑定 `127.0.0.1`；对外暴露请自行加 TLS 反向代理。
- recipe 市场默认从本仓库的 `recipes/manifest.json` 拉取，可用 `SUBA_MARKET_URL` 指向自己的市场。

## License

MIT
