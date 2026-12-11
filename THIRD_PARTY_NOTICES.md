# Third-party notices

suba 自身以 MIT 许可发布（见 `LICENSE`）。分发的二进制包含以下主要第三方组件：

| 组件 | 许可 | 说明 |
| --- | --- | --- |
| Rune (`anomalyco/rune`) | MIT | GPU UI 框架，git rev 固定在 `Cargo.toml` |
| Inter | SIL Open Font License 1.1 | Rune 内置 UI 字体 |
| Parley / fontique / swash | MIT / Apache-2.0 | 文本整形与字体枚举 |
| winit / wgpu / naga | Apache-2.0 / MIT | 窗口与 GPU 后端 |
| rusqlite / SQLite | MIT / Public Domain | 本地数据库 |
| axum / tokio / tower-http | MIT | HTTP 服务 |
| reqwest / rustls / ring | MIT / Apache-2.0 / ISC | 网络与 TLS |
| feed-rs / quick-xml / scraper | MIT / Apache-2.0 | Feed 与 HTML 解析 |
| arboard | MIT / Apache-2.0 | Windows 剪贴板 |
| serde / serde_json / chrono | MIT / Apache-2.0 | 序列化与时间 |

完整依赖树与版本见仓库根目录的 `Cargo.lock`。各组件版权归其作者所有；
发布二进制时请保留本文件与 `LICENSE`。
