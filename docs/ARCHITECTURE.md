# suba 架构

> 订阅采集 + 阅读器。Rust 内核，HTTP API / CLI / Rune 桌面 UI 三种入口。
> 这份文档记录“为什么这样分层”，实现细节见各 crate。

## 1. 目标与边界

| 能力 | 做 | 不做 |
| --- | --- | --- |
| 订阅 | RSS / Atom / JSON Feed、OPML 导入导出、分组 | 社交时间线、推荐算法 |
| 抓取 | 声明式 recipe（CSS / JSON 路径）+ 市场 | 默认执行任意脚本 |
| 阅读 | 三栏阅读器、已读/星标/归档、全文搜索 | 排版引擎、富文本编辑器 |
| 接口 | 一套 `/api/v1`；CLI 与 UI 都是客户端 | 每个入口一套业务逻辑 |

## 2. 分层

```
suba-cli ─┐                     ┌─ suba-api (axum) ─ suba-core (kernel)
          ├─ suba-client ─HTTP──┤                        ├─ store (SQLite/WAL)
suba-ui ──┘                     └─ SSE /events           ├─ collectors (rss/recipe/market)
                                                          └─ scheduler (tokio)
```

- **内核不依赖 UI**：`suba-core` 不知道 axum、clap、Rune。
- **API 是唯一契约**：CLI、桌面 UI、未来的 MCP / 移动端都走同一套接口。
- **UI 可替换**：Rune 只是当前壳；换 Tauri/Web 不影响内核。

## 3. 进程模型

两种运行方式，行为一致：

1. `suba serve`：独立服务，默认 `127.0.0.1:7788`，带后台调度。
2. `suba-ui`：先探测 `/health`；已有服务就复用，否则在**同进程**里起 axum + 调度。

选择同进程而不是 sidecar 的原因：桌面端只分发一个 UI 二进制也能用；HTTP 仍然保留，
所以远程模式（`SUBA_URL`）与 headless 服务器不需要第二套代码。

鉴权：首次启动生成 32 字节 token，写入 `~/.suba/token`；除 `/health` 外都要求
`Authorization: Bearer`。默认只绑定回环地址，避免把本地库暴露到局域网/浏览器 CSRF。

## 4. 数据模型

```
folders(id, name, sort)
feeds(id, title, url, site_url, kind, recipe_id, config, folder_id,
      interval_min, max_items, etag, last_modified, last_fetch, last_error)
items(id, feed_id, guid, title, link, author, summary, content,
      published_at, fetched_at, read, starred, archived)
settings(key, value)
```

- 去重键：`UNIQUE(feed_id, guid)`；guid 缺失时依次退化为 link、内容哈希。
- 历史上限：`max_items` 在写入后按 `COALESCE(published_at, fetched_at)` 裁剪。
- 归档是软隐藏：从列表和未读数消失，但不删行。
- 搜索：MVP 用 `LIKE` 覆盖标题/摘要/正文（对中文无需分词）；数据量上来再换 FTS5 trigram。

## 5. 抓取的三层策略

1. **Feed 自动发现**：直接探测 URL（XML/JSON），再读
   `<link rel="alternate">`，最后尝试 `/feed`、`/rss.xml` 等常见路径。
2. **声明式 recipe**：市场主流。选择器 + 字段映射，支持 HTML 与 JSON API。
3. **recipe 逃生舱**：分页模板、正则、日期格式；仍不执行代码。

没有把“任意 JS 脚本”放进 MVP 是刻意选择：

- 市场是**不可信内容**，默认执行脚本等于把 RCE 面暴露给订阅；
- 声明式覆盖大多数列表页，而且能静态校验、能预览、能在 UI 里编辑；
- 将来要支持脚本，应放在独立进程 + 内存/超时/域名白名单里，而不是 UI 线程。

### recipe 结构

```json
{
  "id": "hacker-news",
  "match": ["news.ycombinator.com"],
  "list": { "selector": "tr.athing", "limit": 30 },
  "fields": {
    "title": { "selector": ".titleline > a" },
    "link": { "selector": ".titleline > a", "attr": "href", "abs": true },
    "published": { "selector": ".age", "attr": "title", "date_format": "%Y-%m-%dT%H:%M:%S" }
  }
}
```

JSON 接口把 `list.selector` 换成 `list.json_path`，字段用 `json` 点号路径
（`items[0].full_name`）。

## 6. 市场

`recipes/manifest.json`：

```json
{ "version": 1, "recipes": [
  { "id": "...", "url": "hacker-news.json", "sha256": "...", "match": ["..."] }
] }
```

- 默认从本仓库 `main` 拉取；`SUBA_MARKET_URL` 可指向私有市场。
- 安装 = 下载 JSON + 校验 sha256 + 落盘 `~/.suba/recipes/<id>.json`。
- 清单缓存到 `~/.suba/market/manifest.json`，断网时回退缓存。
- 同一 manifest 也可以承载“精选订阅源列表”（OPML bundle），与 recipe 市场分开演进。

## 7. 调度与网络

- 30 秒 tick，按 `interval_min` 选到期源；并发上限 4。
- 条件请求：`If-None-Match` / `If-Modified-Since`；304 只更新时间。
- 失败写 `last_error`，不影响其它源；UI/CLI 会显示 `!`。
- 响应体上限 8 MB，超时 30s，连接超时 10s。
- 迁移到生产时建议再加：按 host 限速、指数退避、代理配置。

## 8. API

```
GET  /health
GET/POST   /api/v1/feeds          GET/PATCH/DELETE /feeds/{id}
POST       /api/v1/feeds/{id}/refresh
POST       /api/v1/feeds/{id}/read
GET        /api/v1/items?feed_id=&folder_id=&unread=&starred=&q=&limit=&offset=
GET/PATCH  /api/v1/items/{id}
GET        /api/v1/search?q=
GET/POST   /api/v1/opml
GET        /api/v1/recipes        DELETE /api/v1/recipes/{id}
GET        /api/v1/market?refresh=true
POST       /api/v1/market/install/{id}
POST       /api/v1/discover       GET /stats       GET /events (SSE)
```

分页目前是 offset；条目量上来后换 keyset（`(published_at, id)`）。

## 9. CLI

`suba` 同时是服务端和客户端：

- `serve` 用 tokio + axum + 调度；
- 其余子命令只经 `suba-client` 调 HTTP，不复制业务逻辑；
- `--json` 全命令可用，供脚本 / AI agent 使用；
- `bin` 命名 `suba`，与 `suba-ui` 分开打包。

## 10. Rune UI

Rune 是 GPU 即时布局框架（`anomalyco/rune`，git rev 固定）。要点：

- `AppSpec::{init, setup, poll, on_key, view}`，`view(&State, &mut Cx<State>) -> El`；
- 后台线程用 `Waker`（`Arc<dyn Fn()>`）唤醒重新布局，UI 线程不做网络；
- 三栏：订阅源 / 列表 / 阅读区；`j k Enter r s`；
- 正文先转成段落文本，不引入 HTML/CSS 渲染器（这是 MVP 最大的取舍）；
- 中文字体：`families` 用 CSS 列表
  `"Inter, Microsoft YaHei UI, PingFang SC, Noto Sans CJK SC"`，回退到系统字体；
- 不打包 CEF / Chromium；将来若需要渲染原始网页，再按需接 `browser-pane` 的 sidecar 模式。

## 11. 发布

- CI（ubuntu）：`cargo check/clippy/test`，包含 `suba-ui` 的编译检查。
- `main` push：Windows x64 构建 → 滚动预发布 `dev builds (rolling)`（tag `dev`）。
- `v*.*.*` tag：正式 Release，产物 `suba-<tag>-windows-x64.zip` + sha256。
- UI 构建暂时 `continue-on-error`，保证 CLI 制品不被 UI 阻塞；稳定后去掉。

## 12. 已知取舍 / 下一步

| 项 | 现状 | 下一步 |
| --- | --- | --- |
| 正文渲染 | 纯文本段落 | 块级渲染（标题/列表/代码/图片） |
| UI 搜索 | 命令栏 + `/search` 已接入 | 结果高亮/历史 |
| UI OPML | 拖入 .opml 导入 | 导出与分组编辑 |
| 分发 | zip | 图标、安装器、自动更新 |
| 脚本采集 | 不支持 | 沙箱 JS / WASM，独立进程 |
| 搜索 | LIKE | FTS5 trigram 或 tantivy |
| 同步 | 单机 | WebDAV / S3 快照 |
| MCP | 无 | `/mcp` 工具面复用同一服务层 |
| 打包 | zip | 安装器 / 自动更新（`tar-zst`、`update-delta` 思路） |
