//! suba desktop UI, built on Rune (GPU, no Chromium).
//!
//! The UI is a thin client: it starts the local API in-process when one is not
//! already running, then reads and writes only through suba-client.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rune::tok::{self, type_};
use rune::{
    AppSpec, Cursor, Cx, El, FileDialogOptions, Image, ImageCache, Key, KeyEvent, ScrollSpec,
    TextEdit, TextStyle, Tx, Waker, col, el, row, text,
};

/// Images shown inline per article. The rest stay behind "打开原文".
const MAX_IMAGES: usize = 4;
/// Per-image download cap; larger responses are dropped rather than decoded.
const MAX_IMAGE_BYTES: u64 = 6 * 1024 * 1024;
/// Decode at most this many CSS pixels wide; articles never need more.
const IMAGE_WIDTH_PT: f32 = 720.0;

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Text(String),
    Image(String),
}
use rune_kit::{Kit, TextInput};
use suba_client::Client;
use suba_core::model::{Feed, Folder, Item, ItemFilter, ItemPatch, NewFeed};
use suba_core::util::html_to_text;

const BASE: &str = "http://127.0.0.1:7788";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Clone)]
struct Snapshot {
    rev: u64,
    folders: Vec<Folder>,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    search: Option<String>,
    error: Option<String>,
    notice: Option<String>,
}

#[derive(Clone)]
enum Action {
    Reload(Option<i64>),
    Refresh(Option<i64>),
    MarkRead(i64),
    Star(i64),
    AddUrl(String),
    AddSource {
        url: String,
        title: Option<String>,
        recipe_id: Option<String>,
    },
    InstallPreset(String),
    Fulltext(i64),
    DeleteFeed(i64),
    MarkAllRead(Option<i64>),
    Search(String),
    ImportOpml(PathBuf),
}

impl Action {
    fn publishes(&self) -> bool {
        matches!(
            self,
            Action::Reload(_)
                | Action::Refresh(_)
                | Action::AddUrl(_)
                | Action::AddSource { .. }
                | Action::InstallPreset(_)
                | Action::DeleteFeed(_)
                | Action::MarkAllRead(_)
                | Action::Search(_)
                | Action::ImportOpml(_)
        )
    }
}

struct State {
    client: Client,
    base: String,
    shared: Arc<Mutex<Snapshot>>,
    applied: u64,
    folders: Vec<Folder>,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    sel_feed: Option<i64>,
    sel: usize,
    blocks: Vec<Block>,
    reader_item: Option<i64>,
    image_cache: Option<ImageCache>,
    images: HashMap<String, Image>,
    image_failed: HashSet<String>,
    image_pending: HashSet<String>,
    image_jobs: Arc<Mutex<Vec<(String, Option<Vec<u8>>)>>>,
    image_item: Option<i64>,
    wake: Option<Waker>,
    pending: Option<Action>,
    error: Option<String>,
    notice: Option<String>,
    busy: bool,
    help: bool,
    unread_only: bool,
    dark: bool,
    confirm_delete: Option<i64>,
    command: TextEdit,
    search_query: String,
    searching: bool,
    hover: Option<String>,
    last_auto_reload: f64,
    presets: Vec<suba_core::preset::Preset>,
    presets_open: bool,
    fulltext_attempted: HashSet<i64>,
    status: Arc<Mutex<Option<String>>>,
    wake_slot: Arc<Mutex<Option<Waker>>>,
    status_text: Option<String>,
    booting: bool,
    boot_client: Arc<Mutex<Option<Client>>>,
}

fn set_status(status: &Arc<Mutex<Option<String>>>, message: impl Into<String>) {
    if let Ok(mut slot) = status.lock() {
        *slot = Some(message.into());
    }
}

fn clear_status(status: &Arc<Mutex<Option<String>>>) {
    if let Ok(mut slot) = status.lock() {
        *slot = None;
    }
}

fn wake_once(slot: &Arc<Mutex<Option<Waker>>>) {
    if let Ok(slot) = slot.lock() {
        if let Some(wake) = slot.as_ref() {
            wake();
        }
    }
}

impl State {
    fn init() -> Self {
        if std::env::var("SUBA_DEMO").is_ok() {
            return demo_state();
        }
        let base = std::env::var("SUBA_URL").unwrap_or_else(|_| BASE.to_string());
        let local = base == BASE || base.contains("127.0.0.1") || base.contains("localhost");
        let token = read_token();
        let client = Client::new(&base, token)
            .unwrap_or_else(|_| Client::new(&base, "").expect("http client"));

        // Startup happens off the UI thread: the window paints immediately and shows
        // what it is waiting for (local server, then data) instead of a blank screen.
        let status: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(Some(if local {
            "正在启动本地服务…".to_string()
        } else {
            format!("正在连接 {base}…")
        })));
        let boot_client: Arc<Mutex<Option<Client>>> = Arc::new(Mutex::new(None));
        let wake_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let mut state = Self {
            client,
            base: base.clone(),
            shared: Arc::new(Mutex::new(Snapshot::default())),
            applied: 0,
            folders: Vec::new(),
            feeds: Vec::new(),
            items: Vec::new(),
            sel_feed: None,
            sel: 0,
            blocks: Vec::new(),
            reader_item: None,
            image_cache: None,
            images: HashMap::new(),
            image_failed: HashSet::new(),
            image_pending: HashSet::new(),
            image_jobs: Arc::new(Mutex::new(Vec::new())),
            image_item: None,
            wake: None,
            pending: None,
            error: None,
            notice: None,
            busy: false,
            help: false,
            unread_only: false,
            dark: true,
            confirm_delete: None,
            command: TextEdit::new(""),
            search_query: String::new(),
            searching: false,
            hover: None,
            last_auto_reload: 0.0,
            presets: Vec::new(),
            presets_open: false,
            fulltext_attempted: HashSet::new(),
            status: status.clone(),
            wake_slot: wake_slot.clone(),
            status_text: None,
            booting: true,
            boot_client: boot_client.clone(),
        };
        state.refresh_reader();

        let shared = state.shared.clone();
        let boot_wake = wake_slot.clone();
        std::thread::spawn(move || {
            if local && !ensure_server() {
                clear_status(&status);
                publish(
                    &shared,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Some("本地服务启动失败。请查看数据目录下的 ui.log，或用 suba.exe serve 手动启动后重试。".to_string()),
                    None,
                    None,
                    &None,
                );
                wake_once(&boot_wake);
                return;
            }
            let client = Client::new(&base, read_token())
                .unwrap_or_else(|_| Client::new(&base, "").expect("http client"));
            if let Ok(mut slot) = boot_client.lock() {
                *slot = Some(client.clone());
            }
            if !local {
                set_status(&status, format!("正在连接 {base}…"));
                if let Err(err) = client.health() {
                    clear_status(&status);
                    publish(
                        &shared,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Some(format!(
                            "无法连接 {base}：{err}。确认服务已启动，或检查 SUBA_URL / SUBA_TOKEN。"
                        )),
                        None,
                        None,
                        &None,
                    );
                    wake_once(&boot_wake);
                    return;
                }
            }
            set_status(&status, "正在读取订阅与文章…");
            let (folders, feeds, items, error) = load(&client, None, false);
            clear_status(&status);
            publish(&shared, folders, feeds, items, error, None, None, &None);
            wake_once(&boot_wake);
        });

        // The scheduler collects in the background; nudge the UI so the 10s poll runs even
        // while the window is idle, and so new items appear without user input.
        let tick = wake_slot.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(10));
            wake_once(&tick);
        });

        state
    }

    fn refresh_reader(&mut self) {
        let Some(id) = self.items.get(self.sel).map(|item| item.id) else {
            self.blocks.clear();
            self.reader_item = None;
            return;
        };
        if self.reader_item == Some(id) {
            return;
        }
        let item = &self.items[self.sel];
        let body = if item.content.trim().is_empty() {
            item.summary.clone()
        } else {
            item.content.clone()
        };
        self.blocks = html_blocks(&body, &item.link);
        self.reader_item = Some(id);
    }

    fn unread(&self) -> i64 {
        self.feeds.iter().map(|feed| feed.unread).sum()
    }

    fn selected_feed_title(&self) -> String {
        match self.sel_feed {
            None => "全部文章".to_string(),
            Some(id) => self
                .feeds
                .iter()
                .find(|feed| feed.id == id)
                .map(|feed| feed.title.clone())
                .unwrap_or_else(|| "订阅".to_string()),
        }
    }
}

/// Demo data for headless snapshots and first-run screenshots (SUBA_DEMO=1).
fn demo_state() -> State {
    let feeds: Vec<Feed> = serde_json::from_value(serde_json::json!([
        {
            "id": 1, "title": "少数派", "url": "https://sspai.com/feed",
            "site_url": "https://sspai.com", "kind": "feed", "config": {},
            "folder_id": 1, "interval_min": 30, "max_items": 0,
            "last_fetch": "2026-12-12T08:00:00Z", "unread": 3,
            "created_at": "2026-11-01T00:00:00Z"
        },
        {
            "id": 2, "title": "Hacker News", "url": "https://news.ycombinator.com",
            "site_url": "https://news.ycombinator.com", "kind": "recipe",
            "recipe_id": "hacker-news", "config": {}, "folder_id": 2, "interval_min": 30,
            "max_items": 0, "last_fetch": "2026-12-12T08:05:00Z", "unread": 2,
            "created_at": "2026-11-02T00:00:00Z"
        },
        {
            "id": 3, "title": "阮一峰的网络日志", "url": "https://www.ruanyifeng.com/blog/atom.xml",
            "site_url": "https://www.ruanyifeng.com", "kind": "feed", "config": {},
            "folder_id": 1, "interval_min": 60, "max_items": 0,
            "last_fetch": "2026-12-12T06:00:00Z", "unread": 0,
            "created_at": "2026-11-03T00:00:00Z"
        }
    ]))
    .unwrap_or_default();

    let items: Vec<Item> = serde_json::from_value(serde_json::json!([
        {
            "id": 101, "feed_id": 1, "feed_title": "少数派", "guid": "sspai-1",
            "title": "用 Rust 重写一个阅读器：三个月后的复盘",
            "link": "https://sspai.com/post/1001", "author": "Matrix",
            "summary": "从 Tauri 换到 GPU 原生 UI，启动、内存与手感发生了什么变化。",
            "content": "<p>三个月前，我们把一个订阅阅读器从 WebView 搬到了 GPU 原生 UI。最直观的变化是冷启动：从 1.8 秒降到了 240 毫秒，内存占用也从 180MB 降到了 60MB。</p><p>这篇文章记录三个决定：为什么把业务逻辑全部留在 HTTP API 后面；为什么采集器只接受声明式 recipe；以及为什么中文排版比想象中更值得投入。</p><p>最后一件事：滚动。读者 80% 的时间都在滚动，任何一次掉帧都会被感知到。</p>",
            "published_at": "2026-12-12T03:20:00Z", "fetched_at": "2026-12-12T08:00:00Z",
            "read": false, "starred": false, "archived": false
        },
        {
            "id": 102, "feed_id": 2, "feed_title": "Hacker News", "guid": "hn-1",
            "title": "Show HN: A local-first RSS reader written in Rust",
            "link": "https://news.ycombinator.com/item?id=1", "author": "hn",
            "summary": "SQLite + OPML + declarative scraping recipes, no cloud.",
            "content": "<p>SQLite + OPML + declarative scraping recipes, no cloud. Feedback welcome.</p>",
            "published_at": "2026-12-12T02:10:00Z", "fetched_at": "2026-12-12T08:05:00Z",
            "read": false, "starred": true, "archived": false
        },
        {
            "id": 103, "feed_id": 1, "feed_title": "少数派", "guid": "sspai-2",
            "title": "本周值得关注的 8 个开源项目",
            "link": "https://sspai.com/post/1002", "author": "Matrix",
            "summary": "从终端工具到本地优先应用。",
            "content": "<p>从终端工具到本地优先应用，这一周的清单偏向“能每天用”的项目。</p>",
            "published_at": "2026-12-11T09:00:00Z", "fetched_at": "2026-12-11T10:00:00Z",
            "read": true, "starred": false, "archived": false
        }
    ]))
    .unwrap_or_default();

    let folders: Vec<Folder> = serde_json::from_value(serde_json::json!([
        { "id": 1, "name": "中文阅读", "sort": 0 },
        { "id": 2, "name": "Tech", "sort": 1 }
    ]))
    .unwrap_or_default();

    let mut state = State {
        client: Client::new(BASE, "").expect("http client"),
        base: BASE.to_string(),
        shared: Arc::new(Mutex::new(Snapshot::default())),
        applied: 0,
        folders,
        feeds,
        items,
        sel_feed: None,
        sel: 0,
        blocks: Vec::new(),
        reader_item: None,
        image_cache: None,
        images: HashMap::new(),
        image_failed: HashSet::new(),
        image_pending: HashSet::new(),
        image_jobs: Arc::new(Mutex::new(Vec::new())),
        image_item: None,
        wake: None,
        pending: None,
        error: None,
        notice: None,
        busy: false,
        help: false,
        unread_only: false,
        dark: true,
        confirm_delete: None,
        command: TextEdit::new(""),
        search_query: String::new(),
        searching: false,
        hover: None,
        last_auto_reload: 0.0,
        presets: Vec::new(),
        presets_open: false,
        fulltext_attempted: HashSet::new(),
        status: Arc::new(Mutex::new(None)),
        wake_slot: Arc::new(Mutex::new(None)),
        status_text: None,
        booting: false,
        boot_client: Arc::new(Mutex::new(None)),
    };
    state.refresh_reader();
    state
}

fn read_token() -> String {
    std::env::var("SUBA_TOKEN")
        .ok()
        .or_else(|| {
            std::fs::read_to_string(suba_core::default_data_dir().join("token"))
                .ok()
                .map(|t| t.trim().to_string())
        })
        .unwrap_or_default()
}

fn load(
    client: &Client,
    feed_id: Option<i64>,
    unread_only: bool,
) -> (Vec<Folder>, Vec<Feed>, Vec<Item>, Option<String>) {
    let folders = client.folders().unwrap_or_default();
    let feeds = match client.feeds() {
        Ok(feeds) => feeds,
        Err(err) => return (folders, Vec::new(), Vec::new(), Some(err.to_string())),
    };
    let filter = ItemFilter {
        feed_id,
        unread: unread_only.then_some(true),
        limit: Some(200),
        ..Default::default()
    };
    match client.items(&filter) {
        Ok(items) => (folders, feeds, items, None),
        Err(err) => (folders, feeds, Vec::new(), Some(err.to_string())),
    }
}

fn publish(
    shared: &Arc<Mutex<Snapshot>>,
    folders: Vec<Folder>,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    error: Option<String>,
    notice: Option<String>,
    search: Option<String>,
    wake: &Option<Waker>,
) {
    if let Ok(mut snapshot) = shared.lock() {
        snapshot.rev += 1;
        snapshot.folders = folders;
        snapshot.feeds = feeds;
        snapshot.items = items;
        snapshot.search = search;
        snapshot.error = error;
        snapshot.notice = notice;
    }
    if let Some(wake) = wake {
        wake();
    }
}

fn spawn_action(state: &State, action: Action) {
    let client = state.client.clone();
    let shared = state.shared.clone();
    let wake = state.wake.clone();
    let current_feed = state.sel_feed;
    let unread_only = state.unread_only;
    let status = state.status.clone();
    let scope_title = match &action {
        Action::Refresh(Some(id)) => state
            .feeds
            .iter()
            .find(|feed| feed.id == *id)
            .map(|feed| feed.title.clone()),
        _ => None,
    };
    match &action {
        Action::Refresh(_) => set_status(
            &status,
            match &scope_title {
                Some(title) => format!("正在同步「{title}」…"),
                None => "正在同步全部订阅…".to_string(),
            },
        ),
        Action::AddUrl(url) => set_status(&status, format!("正在抓取 {url}…")),
        Action::ImportOpml(path) => {
            set_status(&status, format!("正在导入 {}…", path.display()))
        }
        Action::DeleteFeed(_) => set_status(&status, "正在删除订阅…"),
        Action::MarkAllRead(_) => set_status(&status, "正在标记全部已读…"),
        Action::Search(query) => set_status(&status, format!("正在搜索「{query}」…")),
        Action::AddSource { url, .. } => set_status(&status, format!("正在订阅 {url}…")),
        Action::InstallPreset(_) => set_status(&status, "正在添加预置订阅…"),
        Action::Fulltext(_) => set_status(&status, "正在抓取全文…"),
        Action::Reload(_) | Action::MarkRead(_) | Action::Star(_) => {}
    }

    std::thread::spawn(move || {
        match action {
        Action::Reload(feed) => {
            let (folders, feeds, items, error) = load(&client, feed, unread_only);
            publish(&shared, folders, feeds, items, error, None, None, &wake);
        }
        Action::Refresh(scope) => {
            let mut inserted = 0i64;
            let mut failed = 0i64;
            let mut total = 0usize;
            if let Some(id) = scope {
                total = 1;
                match client.refresh_feed(id) {
                    Ok(new_items) => inserted += new_items,
                    Err(_) => failed += 1,
                }
            } else if let Ok(feeds) = client.feeds() {
                total = feeds.len();
                for (index, feed) in feeds.iter().enumerate() {
                    set_status(
                        &status,
                        format!(
                            "正在同步 {}/{} · {}…",
                            index + 1,
                            total,
                            feed.title
                        ),
                    );
                    match client.refresh_feed(feed.id) {
                        Ok(new_items) => inserted += new_items,
                        Err(_) => failed += 1,
                    }
                }
            }
            let notice = if total == 0 {
                "没有订阅源，先在命令栏粘贴站点或 Feed 地址".to_string()
            } else if failed > 0 {
                format!("同步完成：+{inserted} 条，{failed} 个源失败（侧栏 ! 可查看）")
            } else {
                format!("同步完成：{total} 个源，+{inserted} 条")
            };
            let (folders, feeds, items, error) =
                load(&client, scope.or(current_feed), unread_only);
            publish(
                &shared,
                folders,
                feeds,
                items,
                error,
                Some(notice),
                None,
                &wake,
            );
        }
        Action::AddUrl(url) => match client.add_feed(&NewFeed {
            url: url.clone(),
            ..Default::default()
        }) {
            Ok(feed) => {
                let notice = if feed.kind == "article" {
                    format!("已导入文章：{}", feed.title)
                } else {
                    format!("已订阅 {}", feed.title)
                };
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error,
                    Some(notice),
                    None,
                    &wake,
                );
            }
            Err(err) => {
                log_line(&format!("subscribe {url}: {err}"));
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error.or(Some(format!("订阅失败：{err}"))),
                    None,
                    None,
                    &wake,
                );
            }
        },
        Action::Fulltext(id) => {
            let notice = match client.fetch_fulltext(id) {
                Ok(_) => None,
                Err(err) => Some(format!("未能抓取全文：{err}")),
            };
            let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
            publish(
                &shared,
                folders,
                feeds,
                items,
                error,
                notice,
                None,
                &wake,
            );
        }
        Action::AddSource {
            url,
            title,
            recipe_id,
        } => match client.add_feed(&NewFeed {
            url: url.clone(),
            title,
            recipe_id,
            ..Default::default()
        }) {
            Ok(feed) => {
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error,
                    Some(format!("已订阅 {}", feed.title)),
                    None,
                    &wake,
                );
            }
            Err(err) => {
                log_line(&format!("subscribe {url}: {err}"));
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error.or(Some(format!("订阅失败：{err}"))),
                    None,
                    None,
                    &wake,
                );
            }
        },
        Action::InstallPreset(id) => match client.install_preset(&id) {
            Ok(result) => {
                let added = result.get("added").and_then(|v| v.as_u64()).unwrap_or(0);
                let failed = result
                    .get("failed")
                    .and_then(|v| v.as_array())
                    .map_or(0, Vec::len);
                let notice = if failed > 0 {
                    format!("已添加 {added} 个源，{failed} 个失败")
                } else {
                    format!("已添加 {added} 个源")
                };
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error,
                    Some(notice),
                    None,
                    &wake,
                );
            }
            Err(err) => {
                log_line(&format!("install preset {id}: {err}"));
                let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
                publish(
                    &shared,
                    folders,
                    feeds,
                    items,
                    error.or(Some(format!("添加预置失败：{err}"))),
                    None,
                    None,
                    &wake,
                );
            }
        },
        Action::DeleteFeed(id) => {
            let _ = client.delete_feed(id);
            let filter = if current_feed == Some(id) {
                None
            } else {
                current_feed
            };
            let (folders, feeds, items, error) = load(&client, filter, unread_only);
            publish(
                &shared,
                folders,
                feeds,
                items,
                error,
                Some("已删除订阅".to_string()),
                None,
                &wake,
            );
        }
        Action::MarkAllRead(scope) => {
            if let Some(id) = scope {
                let _ = client.mark_feed_read(id);
            } else if let Ok(feeds) = client.feeds() {
                for feed in feeds {
                    let _ = client.mark_feed_read(feed.id);
                }
            }
            let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
            publish(
                &shared,
                folders,
                feeds,
                items,
                error,
                Some("已全部标记为已读".to_string()),
                None,
                &wake,
            );
        }
        Action::Search(query) => {
            let folders = client.folders().unwrap_or_default();
            let feeds = client.feeds().unwrap_or_default();
            match client.search(&query) {
                Ok(items) => {
                    let notice = if items.is_empty() {
                        Some("没有匹配的文章".to_string())
                    } else {
                        None
                    };
                    publish(
                        &shared,
                        folders,
                        feeds,
                        items,
                        None,
                        notice,
                        Some(query),
                        &wake,
                    );
                }
                Err(err) => {
                    log_line(&format!("search {query}: {err}"));
                    publish(
                        &shared,
                        folders,
                        feeds,
                        Vec::new(),
                        Some(err.to_string()),
                        None,
                        Some(query),
                        &wake,
                    );
                }
            }
        }
        Action::ImportOpml(path) => {
            let imported = std::fs::read(&path).map_err(|err| err.to_string());
            match imported {
                Ok(bytes) => match client.import_opml(&bytes) {
                    Ok(count) => {
                        let (folders, feeds, items, error) =
                            load(&client, current_feed, unread_only);
                        publish(
                            &shared,
                            folders,
                            feeds,
                            items,
                            error,
                            Some(format!("已导入 {count} 个订阅")),
                            None,
                            &wake,
                        );
                    }
                    Err(err) => {
                        log_line(&format!("import {}: {err}", path.display()));
                        let (folders, feeds, items, error) =
                            load(&client, current_feed, unread_only);
                        publish(
                            &shared,
                            folders,
                            feeds,
                            items,
                            error.or(Some(format!("导入失败：{err}"))),
                            None,
                            None,
                            &wake,
                        );
                    }
                },
                Err(err) => {
                    log_line(&format!("read {}: {err}", path.display()));
                    publish(
                        &shared,
                        client.folders().unwrap_or_default(),
                        client.feeds().unwrap_or_default(),
                        Vec::new(),
                        Some(format!("读不到 OPML 文件：{err}")),
                        None,
                        None,
                        &wake,
                    );
                }
            }
        }
        Action::MarkRead(id) => {
            let _ = client.patch_item(
                id,
                &ItemPatch {
                    read: Some(true),
                    ..Default::default()
                },
            );
        }
        Action::Star(id) => {
            let star = client.item(id).map(|item| !item.starred).unwrap_or(true);
            let _ = client.patch_item(
                id,
                &ItemPatch {
                    starred: Some(star),
                    ..Default::default()
                },
            );
            let (folders, feeds, items, error) = load(&client, current_feed, unread_only);
            publish(
                &shared,
                folders,
                feeds,
                items,
                error,
                Some(if star {
                    "已加星标".to_string()
                } else {
                    "已取消星标".to_string()
                }),
                None,
                &wake,
            );
        }
        }
        clear_status(&status);
    });
}

fn log_line(message: &str) {
    use std::io::Write;
    let path = suba_core::default_data_dir().join("ui.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            file,
            "{} {}",
            chrono::Local::now().format("%Y-%m-%dT%H:%M:%S"),
            message
        );
    }
}

fn ensure_server() -> bool {
    if probe() {
        return true;
    }
    log_line("starting local API on 127.0.0.1:7788");
    let data_dir = suba_core::default_data_dir();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(err) => {
                log_line(&format!("build runtime: {err}"));
                eprintln!("suba-ui: build runtime: {err}");
                return;
            }
        };
        runtime.block_on(async move {
            match suba_core::Core::open(&data_dir) {
                Ok(core) => {
                    suba_core::scheduler::spawn(core.clone());
                    if let Err(err) = suba_api::serve(core, "127.0.0.1:7788").await {
                        log_line(&format!("serve: {err}"));
                        eprintln!("suba-ui: serve: {err}");
                    }
                }
                Err(err) => {
                    log_line(&format!("open core: {err}"));
                    eprintln!("suba-ui: open core: {err}");
                }
            }
        });
    });
    for _ in 0..120 {
        if probe() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn probe() -> bool {
    reqwest::blocking::get(format!("{BASE}/health"))
        .map(|resp| resp.status().is_success())
        .unwrap_or(false)
}

fn poll(state: &mut State, now: f64, _tx: &mut Tx) -> bool {
    if let Some(client) = state.boot_client.lock().ok().and_then(|mut slot| slot.take()) {
        state.client = client;
    }
    if let Some(action) = state.pending.take() {
        if action.publishes() {
            state.busy = true;
        }
        spawn_action(state, action);
    }

    let mut changed = false;
    if let Ok(slot) = state.status.lock() {
        if *slot != state.status_text {
            state.status_text = slot.clone();
            changed = true;
        }
    }
    if let Ok(snapshot) = state.shared.lock() {
        if snapshot.rev > state.applied {
            state.applied = snapshot.rev;
            let selected_id = state.items.get(state.sel).map(|item| item.id);
            let selected_before = state
                .items
                .get(state.sel)
                .map(|item| (item.id, item.content.clone()));
            state.folders = snapshot.folders.clone();
            state.feeds = snapshot.feeds.clone();
            state.items = snapshot.items.clone();
            state.searching = snapshot.search.is_some();
            state.search_query = snapshot.search.clone().unwrap_or_default();
            state.error = snapshot.error.clone();
            // Silent background reloads carry no notice; keep the last receipt on screen.
            if snapshot.notice.is_some() {
                state.notice = snapshot.notice.clone();
            }
            state.busy = false;
            state.booting = false;
            if let Some(id) = state.sel_feed {
                if !state.feeds.iter().any(|feed| feed.id == id) {
                    state.sel_feed = None;
                }
            }
            // Keep the reading position across background refreshes: a new item at the
            // top must not silently change the article under the reader.
            match selected_id.and_then(|id| state.items.iter().position(|item| item.id == id)) {
                Some(index) => state.sel = index,
                None if state.sel >= state.items.len() => {
                    state.sel = state.items.len().saturating_sub(1)
                }
                None => {}
            }
            let selected_after = state
                .items
                .get(state.sel)
                .map(|item| (item.id, item.content.clone()));
            if selected_before != selected_after {
                // A full-text fetch replaced the body while the same item stayed selected;
                // force the reader (and its image loader) to re-parse it.
                state.reader_item = None;
                state.image_item = None;
            }
            changed = true;
        }
    }
    if changed {
        state.refresh_reader();
    }

    // Fetch results land here as raw bytes; decoding happens on Rune's image workers.
    if let Ok(mut queue) = state.image_jobs.lock() {
        let jobs = std::mem::take(&mut *queue);
        for (url, bytes) in jobs {
            if !state.image_pending.remove(&url) {
                continue;
            }
            match bytes {
                Some(bytes) if !bytes.is_empty() => match &state.image_cache {
                    Some(cache) => {
                        let image = cache.load_scaled(bytes, IMAGE_WIDTH_PT, 1.0);
                        state.images.insert(url, image);
                    }
                    None => {
                        state.image_failed.insert(url);
                    }
                },
                _ => {
                    state.image_failed.insert(url);
                }
            }
            changed = true;
        }
    }

    let selected = state.items.get(state.sel).map(|item| item.id);
    if selected != state.image_item {
        state.image_item = selected;
        state.images.clear();
        state.image_failed.clear();
        state.image_pending.clear();
        if let Ok(mut queue) = state.image_jobs.lock() {
            queue.clear();
        }
        if selected.is_some() {
            start_image_loads(state);
        }
        changed = true;
    }

    // Excerpt-only feeds: fetch the linked article once per item in this session. The body is
    // cached in the store, so the next open renders instantly.
    if changed
        && state.pending.is_none()
        && !state.busy
        && !state.booting
        && !state.help
        && !state.searching
        && !state.presets_open
    {
        if let Some(item) = state.items.get(state.sel) {
            let id = item.id;
            let link = item.link.clone();
            let body = if item.content.trim().is_empty() {
                item.summary.clone()
            } else {
                item.content.clone()
            };
            let text = html_to_text(&body);
            let teaser = text.contains("Read on ")
                || text.contains("阅读全文")
                || text.contains("继续阅读")
                || text.contains("Read the full");
            if (text.chars().count() < 600 || teaser)
                && !link.is_empty()
                && !state.fulltext_attempted.contains(&id)
            {
                state.fulltext_attempted.insert(id);
                set_status(&state.status, "正在抓取全文…");
                state.pending = Some(Action::Fulltext(id));
            }
        }
    }

    // The server's scheduler collects in the background; poll the local API so new
    // items and unread counts show up without a manual refresh.
    if state.pending.is_none()
        && !state.busy
        && !state.booting
        && !state.searching
        && now - state.last_auto_reload >= 10.0
    {
        state.last_auto_reload = now;
        spawn_action(state, Action::Reload(state.sel_feed));
    }

    changed
}

fn mark_selected(state: &mut State) -> bool {
    let Some(item) = state.items.get_mut(state.sel) else {
        return false;
    };
    let id = item.id;
    let feed_id = item.feed_id;
    item.read = true;
    if let Some(feed) = state.feeds.iter_mut().find(|feed| feed.id == feed_id) {
        feed.unread = (feed.unread - 1).max(0);
    }
    state.pending = Some(Action::MarkRead(id));
    true
}

fn open_market(state: &mut State) {
    state.help = false;
    state.searching = false;
    state.presets_open = true;
    match state.client.presets() {
        Ok(presets) => {
            state.presets = presets;
            state.notice = None;
        }
        Err(err) => {
            state.presets.clear();
            state.notice = Some(format!("读取预置失败：{err}"));
        }
    }
}

fn clipboard_text() -> Option<String> {
    #[cfg(windows)]
    {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn open_url(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
}

fn looks_like_url(text: &str) -> bool {
    let text = text.trim();
    if text.starts_with("http://") || text.starts_with("https://") {
        return true;
    }
    !text.contains(char::is_whitespace) && text.contains('.')
}

fn submit_command(state: &mut State) {
    let text = state.command.text.trim().to_string();
    if text.is_empty() {
        state.notice = Some("输入搜索词，或粘贴站点 / Feed 地址".to_string());
        return;
    }
    if looks_like_url(&text) {
        state.notice = Some(format!("正在订阅 {text}"));
        state.pending = Some(Action::AddUrl(text));
    } else {
        state.searching = true;
        state.search_query = text.clone();
        state.notice = Some(format!("搜索：{text}"));
        state.pending = Some(Action::Search(text));
    }
}

fn clear_search(state: &mut State) {
    state.command = TextEdit::new("");
    state.searching = false;
    state.search_query.clear();
    state.pending = Some(Action::Reload(state.sel_feed));
}

fn on_key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if state.help {
        if matches!(&event.key, Key::Escape)
            || matches!(&event.key, Key::Text(t) if t.as_str() == "?" || t.as_str() == "h")
        {
            state.help = false;
            return true;
        }
        return false;
    }

    if matches!(&event.key, Key::Escape) && state.searching {
        clear_search(state);
        return true;
    }

    if matches!(&event.key, Key::Escape) && state.presets_open {
        state.presets_open = false;
        return true;
    }

    if matches!(&event.key, Key::Escape) {
        state.confirm_delete = None;
        state.notice = None;
        return true;
    }

    let down = matches!(&event.key, Key::Down)
        || matches!(&event.key, Key::Text(t) if t.as_str() == "j");
    let up = matches!(&event.key, Key::Up)
        || matches!(&event.key, Key::Text(t) if t.as_str() == "k");

    if down {
        if !state.items.is_empty() {
            state.sel = (state.sel + 1).min(state.items.len() - 1);
            state.refresh_reader();
            if let Some(id) = state.items.get(state.sel).map(|item| item.id) {
                tx.scroll_into_view_in("list", format!("item-{id}"));
            }
            if state
                .items
                .get(state.sel)
                .map(|item| !item.read)
                .unwrap_or(false)
            {
                mark_selected(state);
            }
        }
        return true;
    }
    if up {
        if !state.items.is_empty() {
            state.sel = state.sel.saturating_sub(1);
            state.refresh_reader();
            if let Some(id) = state.items.get(state.sel).map(|item| item.id) {
                tx.scroll_into_view_in("list", format!("item-{id}"));
            }
        }
        return true;
    }

    if matches!(&event.key, Key::Enter) {
        mark_selected(state);
        return true;
    }

    let key = match &event.key {
        Key::Text(t) => t.as_str(),
        _ => {
            state.confirm_delete = None;
            return false;
        }
    };

    match key {
        "x" => {
            if let Some(feed_id) = state.sel_feed {
                if state.confirm_delete == Some(feed_id) {
                    state.confirm_delete = None;
                    state.sel_feed = None;
                    state.notice = Some("正在删除订阅…".to_string());
                    state.pending = Some(Action::DeleteFeed(feed_id));
                } else {
                    state.confirm_delete = Some(feed_id);
                    state.notice = Some("再按一次 x 删除该订阅".to_string());
                }
                return true;
            }
            state.notice = Some("先选中左侧一个订阅源，再按 x 删除".to_string());
            true
        }
        "a" => {
            match clipboard_text() {
                Some(text) => {
                    let url = text.lines().next().unwrap_or("").trim().to_string();
                    if (url.starts_with("http://") || url.starts_with("https://"))
                        && !url.contains(char::is_whitespace)
                    {
                        state.notice = Some(format!("正在订阅 {url}"));
                        state.pending = Some(Action::AddUrl(url));
                    } else {
                        state.notice =
                            Some("剪贴板里没有 http(s) 地址（先复制站点或 Feed 链接）".to_string());
                    }
                }
                None => state.notice = Some("读不到剪贴板".to_string()),
            }
            true
        }
        "m" => {
            open_market(state);
            true
        }
        "f" => {
            if let Some(id) = state.items.get(state.sel).map(|item| item.id) {
                state.notice = None;
                set_status(&state.status, "正在抓取全文…");
                state.pending = Some(Action::Fulltext(id));
            }
            true
        }
        "o" => {
            if let Some(link) = state
                .items
                .get(state.sel)
                .map(|item| item.link.clone())
                .filter(|link| !link.is_empty())
            {
                open_url(&link);
            }
            true
        }
        "r" => {
            state.notice = Some("正在刷新…".to_string());
            state.pending = Some(Action::Refresh(state.sel_feed));
            true
        }
        "s" => {
            if let Some(item) = state.items.get(state.sel) {
                let id = item.id;
                state.pending = Some(Action::Star(id));
            }
            true
        }
        "A" => {
            state.notice = Some("正在标记为已读…".to_string());
            state.pending = Some(Action::MarkAllRead(state.sel_feed));
            true
        }
        "u" => {
            state.unread_only = !state.unread_only;
            state.notice = Some(if state.unread_only {
                "只看未读".to_string()
            } else {
                "显示全部文章".to_string()
            });
            state.pending = Some(Action::Reload(state.sel_feed));
            true
        }
        "t" => {
            state.dark = !state.dark;
            true
        }
        "?" | "h" => {
            state.help = true;
            true
        }
        _ => {
            state.confirm_delete = None;
            false
        }
    }
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    cx.press_cursor(Cursor::Pointer);
    let theme = tok::theme(state.dark);
    let accent = tok::accent(0, state.dark);
    let kit = Kit::neutral(state.dark);

    if state.booting {
        let status = state
            .status_text
            .clone()
            .unwrap_or_else(|| "正在启动…".to_string());
        let remote = state.base != BASE
            && !state.base.contains("127.0.0.1")
            && !state.base.contains("localhost");
        let hint = if remote {
            "界面只通过远程 API 读取，不直接访问数据库；若长时间无响应，请检查服务地址、SUBA_URL 与 SUBA_TOKEN。"
        } else {
            "首次启动会拉起本地服务并打开数据库，通常 1–2 秒。订阅、已读和星标都只保存在本机。"
        };
        return col()
            .w_full()
            .h_full()
            .padding(56.0)
            .gap(12.0)
            .fill(theme.bg)
            .child(el().grow(1.0))
            .child(
                text("suba")
                    .font(TextStyle::new(30.0, 700.0))
                    .color(theme.text),
            )
            .child(
                text(status)
                    .wrap()
                    .w_full()
                    .font(TextStyle::new(16.0, 500.0))
                    .color(accent),
            )
            .child(
                text(hint)
                    .wrap()
                    .w_full()
                    .font(TextStyle::new(14.0, 400.0).lh(22.0))
                    .color(theme.text_secondary),
            )
            .child(el().grow(1.2));
    }

    let selected_error = state
        .sel_feed
        .and_then(|id| state.feeds.iter().find(|feed| feed.id == id))
        .and_then(|feed| feed.last_error.clone());
    let footer = if let Some(err) = &state.error {
        text(err.clone())
            .truncate()
            .font(type_::LABEL)
            .color(tok::accent(2, state.dark))
    } else if let Some(status) = &state.status_text {
        text(status.clone())
            .truncate()
            .font(type_::LABEL)
            .color(accent)
    } else if let Some(notice) = &state.notice {
        text(notice.clone()).font(type_::LABEL).color(theme.text_secondary)
    } else if let Some(err) = &selected_error {
        text(format!("源错误：{err}"))
            .truncate()
            .font(type_::LABEL)
            .color(tok::accent(2, state.dark))
    } else {
        text("a 订阅  ·  ? 帮助")
            .font(type_::LABEL)
            .color(theme.text_secondary)
    };

    let mut nav: Vec<El> = Vec::new();
    for folder in &state.folders {
        let members: Vec<&Feed> = state
            .feeds
            .iter()
            .filter(|feed| feed.folder_id == Some(folder.id))
            .collect();
        if members.is_empty() {
            continue;
        }
        nav.push(
            text(folder.name.clone())
                .truncate()
                .font(type_::SECTION)
                .color(theme.text_secondary),
        );
        for feed in members {
            nav.push(feed_row(
                state,
                Some(feed.id),
                feed.title.as_str(),
                feed.unread,
                feed.last_error.is_some(),
                theme,
            ));
        }
    }
    for feed in state.feeds.iter().filter(|feed| feed.folder_id.is_none()) {
        nav.push(feed_row(
            state,
            Some(feed.id),
            feed.title.as_str(),
            feed.unread,
            feed.last_error.is_some(),
            theme,
        ));
    }

    let feed_nav = col()
        .w_full()
        .gap(2.0)
        .scroll(ScrollSpec::default())
        .child(feed_row(
            state,
            None,
            "全部",
            state.feeds.iter().map(|feed| feed.unread).sum(),
            false,
            theme,
        ))
        .children(nav);

    let sidebar = col()
        .w(232.0)
        .h_full()
        .padding(12.0)
        .gap(2.0)
        .fill(theme.card)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text("suba").font(type_::TITLE).color(theme.text))
                .child(
                    text(format!("{} 未读", state.unread()))
                        .font(type_::LABEL)
                        .color(theme.text_secondary),
                ),
        )
        .child(el().w_full().h(1.0).fill(theme.separator))
        .child(feed_nav.w_full().grow(1.0).min_h(0.0))
        .child(el().w_full().h(1.0).fill(theme.separator))
        .child(
            text("订阅市场…")
                .key("market-entry")
                .font(type_::LABEL)
                .color(accent)
                .on_press(|state: &mut State, _tx: &mut Tx| open_market(state)),
        )
        .child(
            text("导出 OPML…")
                .font(type_::LABEL)
                .color(accent)
                .on_press(|state: &mut State, tx: &mut Tx| {
                    let mut options = FileDialogOptions::new();
                    options.title = "导出 OPML".to_string();
                    options.file_name = Some("subscriptions.opml".to_string());
                    options
                        .filters
                        .push(("OPML".to_string(), vec!["opml".to_string()]));
                    tx.save_file(options, |state: &mut State, result, _tx| match result {
                        Ok(Some(path)) => match state.client.export_opml() {
                            Ok(body) => match std::fs::write(&path, body) {
                                Ok(()) => {
                                    state.notice =
                                        Some(format!("已导出到 {}", path.display()));
                                }
                                Err(err) => {
                                    log_line(&format!("export {}: {err}", path.display()));
                                    state.notice = Some(format!("写文件失败：{err}"));
                                }
                            },
                            Err(err) => {
                                log_line(&format!("export opml: {err}"));
                                state.notice = Some(format!("导出失败：{err}"));
                            }
                        },
                        Ok(None) => {}
                        Err(err) => {
                            state.notice = Some(format!("无法打开保存对话框：{err}"));
                        }
                    });
                }),
        )
        .child(el().w_full().h(1.0).fill(theme.separator))
        .child(footer);

    let header_title = if state.presets_open {
        "订阅市场".to_string()
    } else if state.searching && !state.search_query.is_empty() {
        format!("搜索：{}", state.search_query)
    } else {
        state.selected_feed_title()
    };
    let synced_at = state.feeds.iter().filter_map(|feed| feed.last_fetch).max();
    let count = if let Some(status) = &state.status_text {
        status.clone()
    } else if state.busy {
        "同步中…".to_string()
    } else {
        let prefix = if state.unread_only { "未读 · " } else { "" };
        match synced_at {
            Some(at) => format!(
                "{prefix}{} 篇 · {} 同步",
                state.items.len(),
                at.with_timezone(&chrono::Local).format("%H:%M")
            ),
            None => format!("{prefix}{} 篇", state.items.len()),
        }
    };

    let command_input = TextInput::new(&state.command)
        .label("搜索文章或订阅地址")
        .placeholder("搜索文章，或粘贴站点 / Feed 地址后回车")
        .width(None)
        .height(34.0)
        .clear_button()
        .on_edit(|s: &mut State| &mut s.command)
        .on_change(|s: &mut State, _tx: &mut Tx| {
            if s.searching && s.command.text.is_empty() {
                clear_search(s);
            }
        })
        .on_submit(|s: &mut State, tx: &mut Tx| {
            submit_command(s);
            tx.blur();
        })
        .on_key(|s: &mut State, ev: &KeyEvent, _tx: &mut Tx| {
            if matches!(&ev.key, Key::Escape) && s.searching {
                clear_search(s);
                true
            } else {
                false
            }
        })
        .build(&kit)
        .key("command");

    let list_header = col()
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .gap(8.0)
                .child(
                    text(header_title)
                        .truncate()
                        .font(type_::TITLE)
                        .color(theme.text),
                )
                .child(
                    text(count).truncate().font(type_::LABEL).color(
                        if state.status_text.is_some() {
                            accent
                        } else {
                            theme.text_secondary
                        },
                    ),
                ),
        )
        .child(command_input)
        .child(
            text("回车搜索 / 订阅 · a 剪贴板订阅 · ? 帮助")
                .truncate()
                .font(type_::LABEL)
                .color(theme.text_secondary),
        );

    let list_body = col()
        .key("list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(2.0)
        .fill(theme.bg)
        .scroll(ScrollSpec::default())
        .children(state.items.iter().enumerate().map(|(index, item)| {
            let when = item
                .published_at
                .or(Some(item.fetched_at))
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let selected = index == state.sel;
            let item_key = format!("item-{}", item.id);
            let hovered = state.hover.as_deref() == Some(item_key.as_str());
            let mut entry = col()
                .key(item_key.clone())
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(if selected || hovered { theme.hover } else { theme.bg })
                .child(
                    text(item.title.clone())
                        .wrap()
                        .font(type_::BODY)
                        .color(if item.read {
                            theme.text_secondary
                        } else {
                            theme.text
                        }),
                )
                .child(
                    text(format!("{}  ·  {}", item.feed_title, when))
                        .truncate()
                        .font(type_::LABEL)
                        .color(theme.text_secondary),
                );
            if !item.read {
                entry = entry.child(text("未读").font(type_::LABEL).color(accent));
            }
            if item.starred {
                entry = entry.child(text("★ 星标").font(type_::LABEL).color(accent));
            }
            let hover_key = item_key.clone();
            entry
                .on_hover_change(move |s: &mut State, on: bool, _tx: &mut Tx| {
                    if on {
                        s.hover = Some(hover_key.clone());
                    } else if s.hover.as_deref() == Some(hover_key.as_str()) {
                        s.hover = None;
                    }
                })
                .on_press(move |s: &mut State| {
                s.sel = index;
                s.help = false;
                let todo = s
                    .items
                    .get(index)
                    .filter(|item| !item.read)
                    .map(|item| (item.id, item.feed_id));
                if let Some((id, feed_id)) = todo {
                    if let Some(item) = s.items.get_mut(index) {
                        item.read = true;
                    }
                    if let Some(feed) = s.feeds.iter_mut().find(|feed| feed.id == feed_id) {
                        feed.unread = (feed.unread - 1).max(0);
                    }
                    s.pending = Some(Action::MarkRead(id));
                }
                s.refresh_reader();
            })
        }));

    let list = col()
        .w(392.0)
        .h_full()
        .fill(theme.bg)
        .child(list_header)
        .child(el().w_full().h(1.0).fill(theme.separator))
        .child(list_body);

    let reader_key = if state.presets_open {
        "market".to_string()
    } else {
        state
            .items
            .get(state.sel)
            .map(|item| format!("reader-{}", item.id))
            .unwrap_or_else(|| "reader-empty".to_string())
    };
    let reader = col()
        .key(reader_key)
        .selection_group(true)
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .padding(28.0)
        .gap(10.0)
        .fill(theme.bg)
        .scroll(ScrollSpec::default())
        .children(if state.help {
            help_content(theme, state.base.as_str())
        } else if state.presets_open {
            preset_content(state, theme)
        } else {
            reader_content(state, theme)
        });

    row()
        .w_full()
        .h_full()
        .fill(theme.bg)
        .on_drop_files(|state: &mut State, paths: &[PathBuf], _tx: &mut Tx| {
            let opml = paths.iter().find(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.eq_ignore_ascii_case("opml") || ext.eq_ignore_ascii_case("xml"))
                    .unwrap_or(false)
            });
            match opml {
                Some(path) => {
                    state.notice = Some(format!("正在导入 {}", path.display()));
                    state.pending = Some(Action::ImportOpml(path.clone()));
                }
                None => state.notice = Some("请拖入一个 .opml 文件".to_string()),
            }
        })
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(theme.separator))
        .child(list)
        .child(el().w(1.0).h_full().fill(theme.separator))
        .child(reader)
}

fn feed_row(
    state: &State,
    id: Option<i64>,
    title: &str,
    unread: i64,
    error: bool,
    theme: tok::Theme,
) -> El {
    let selected = state.sel_feed == id;
    let label = if unread > 0 {
        format!("{title}  ({unread})")
    } else {
        title.to_string()
    };
    let key = format!(
        "feed-{}",
        id.map(|v| v.to_string()).unwrap_or_else(|| "all".into())
    );
    let hovered = state.hover.as_deref() == Some(key.as_str());
    let hover_key = key.clone();
    col()
        .key(key)
        .w_full()
        .padding(8.0)
        .radius(6.0)
        .fill(if selected || hovered {
            theme.hover
        } else {
            theme.card
        })
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    text(label)
                        .truncate()
                        .grow(1.0)
                        .font(type_::BODY)
                        .color(theme.text),
                )
                .children(if error {
                    vec![text("!")
                        .font(type_::LABEL)
                        .color(tok::accent(2, true))]
                } else {
                    Vec::new()
                }),
        )
        .on_hover_change(move |s: &mut State, on: bool, _tx: &mut Tx| {
            if on {
                s.hover = Some(hover_key.clone());
            } else if s.hover.as_deref() == Some(hover_key.as_str()) {
                s.hover = None;
            }
        })
        .on_press(move |s: &mut State| {
            s.sel_feed = id;
            s.sel = 0;
            s.help = false;
            s.presets_open = false;
            s.searching = false;
            s.search_query.clear();
            s.confirm_delete = None;
            s.notice = None;
            s.pending = Some(Action::Reload(id));
        })
}

fn help_content(theme: tok::Theme, base: &str) -> Vec<El> {
    let rows = [
        ("顶部输入框", "回车搜索文章，或粘贴站点 / Feed 地址订阅"),
        ("a", "从剪贴板订阅（复制站点或 Feed 链接）"),
        ("拖入 .opml", "导入 OPML 订阅（也可以拖 .xml）"),
        ("j / k ↓ / ↑", "在文章间移动"),
        ("Enter", "标记已读"),
        ("s", "星标 / 取消星标"),
        ("m", "打开订阅市场（预置订阅包）"),
        ("文章链接", "公众号文章链接直接回车导入，归入「公众号文章」文件夹"),
        ("f", "抓取原文全文（失败时可重试）"),
        ("o", "在浏览器打开原文"),
        ("r", "刷新当前源（未选源则全部）"),
        ("A", "当前源全部已读"),
        ("u", "只看未读 / 显示全部"),
        ("t", "切换深色 / 浅色"),
        ("x x", "删除当前订阅源（按两次）"),
        ("? / h", "显示 / 关闭本帮助"),
        ("Esc", "关闭提示"),
    ];
    let mut els = vec![
        text("快捷键")
            .wrap()
            .w_full()
            .font(TextStyle::new(22.0, 600.0))
            .color(theme.text),
        text(format!("suba v{VERSION}  ·  API: {base}"))
            .wrap()
            .w_full()
            .font(type_::LABEL)
            .color(theme.text_secondary),
        el().w_full().h(1.0).fill(theme.separator),
    ];
    for (key, desc) in rows {
        els.push(
            row()
                .w_full()
                .gap(16.0)
                .child(
                    text(key)
                        .font(TextStyle::new(13.0, 600.0))
                        .color(tok::accent(0, true)),
                )
                .child(
                    text(desc)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0)
                        .font(TextStyle::new(14.0, 400.0).lh(22.0))
                        .color(theme.text),
                ),
        );
    }
    els
}

fn preset_content(state: &State, theme: tok::Theme) -> Vec<El> {
    let mut els = vec![
        text("订阅市场")
            .wrap()
            .w_full()
            .font(TextStyle::new(24.0, 600.0))
            .color(theme.text),
        text("公共订阅打包成预置：只添加你需要的源；摘要型源会在阅读时自动抓取全文。")
            .wrap()
            .w_full()
            .font(type_::LABEL)
            .color(theme.text_secondary),
        el().w_full().h(1.0).fill(theme.separator),
    ];
    if state.presets.is_empty() {
        els.push(
            text("没有找到预置。安装包应包含 presets/ 目录；也可以用顶部命令栏直接订阅。")
                .wrap()
                .w_full()
                .font(type_::BODY)
                .color(theme.text_secondary),
        );
        return els;
    }

    for preset in &state.presets {
        let mut card = col()
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .radius(8.0)
            .fill(theme.card)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(
                        text(preset.title.clone())
                            .font(TextStyle::new(16.0, 600.0))
                            .color(theme.text),
                    )
                    .child(
                        text(format!("{} 个源", preset.sources.len()))
                            .font(type_::LABEL)
                            .color(theme.text_secondary),
                    ),
            )
            .child(
                text(preset.description.clone())
                    .wrap()
                    .w_full()
                    .font(type_::LABEL)
                    .color(theme.text_secondary),
            );

        for source in &preset.sources {
            let subscribed = state.feeds.iter().any(|feed| feed.url == source.url);
            let label = if source.title.is_empty() {
                source.url.clone()
            } else {
                source.title.clone()
            };
            let action: El = if subscribed {
                text("已订阅")
                    .font(type_::LABEL)
                    .color(theme.text_secondary)
            } else {
                let url = source.url.clone();
                let title = (!source.title.is_empty()).then(|| source.title.clone());
                let recipe_id = source.recipe_id.clone();
                text("添加")
                    .font(type_::LABEL)
                    .color(tok::accent(0, true))
                    .on_press(move |state: &mut State| {
                        set_status(&state.status, format!("正在订阅 {url}…"));
                        state.pending = Some(Action::AddSource {
                            url: url.clone(),
                            title: title.clone(),
                            recipe_id: recipe_id.clone(),
                        });
                    })
            };
            card = card.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .justify_between()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(label)
                                    .truncate()
                                    .font(TextStyle::new(13.5, 500.0))
                                    .color(theme.text),
                            )
                            .child(
                                text(source.url.clone())
                                    .truncate()
                                    .font(type_::LABEL)
                                    .color(theme.text_secondary),
                            ),
                    )
                    .child(action),
            );
        }

        let preset_id = preset.id.clone();
        card = card.child(
            text("添加全部")
                .font(type_::LABEL)
                .color(tok::accent(0, true))
                .on_press(move |state: &mut State| {
                    set_status(&state.status, "正在添加预置订阅…".to_string());
                    state.pending = Some(Action::InstallPreset(preset_id.clone()));
                }),
        );
        els.push(card);
    }
    els
}

fn reader_content(state: &State, theme: tok::Theme) -> Vec<El> {
    let Some(item) = state.items.get(state.sel) else {
        if state.searching {
            return vec![
                text(format!("没有找到与「{}」匹配的文章", state.search_query))
                    .wrap()
                    .w_full()
                    .font(TextStyle::new(20.0, 600.0))
                    .color(theme.text),
                text("换个关键词，或按 Esc 退出搜索。")
                    .wrap()
                    .w_full()
                    .font(type_::BODY)
                    .color(theme.text_secondary),
            ];
        }
        if let Some(feed_id) = state.sel_feed {
            if let Some(feed) = state.feeds.iter().find(|feed| feed.id == feed_id) {
                let mut empty = vec![
                    text(format!("「{}」暂无文章", feed.title))
                        .wrap()
                        .w_full()
                        .font(TextStyle::new(20.0, 600.0))
                        .color(theme.text),
                    text(match feed.last_fetch {
                        Some(at) => format!(
                            "上次抓取：{}",
                            at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
                        ),
                        None => "还没有抓取记录".to_string(),
                    })
                    .wrap()
                    .w_full()
                    .font(type_::LABEL)
                    .color(theme.text_secondary),
                ];
                if let Some(err) = &feed.last_error {
                    empty.push(
                        text(format!("源错误：{err}"))
                            .wrap()
                            .w_full()
                            .font(type_::LABEL)
                            .color(tok::accent(2, state.dark)),
                    );
                }
                empty.push(
                    text("按 r 立即刷新；之后会自动同步。")
                        .wrap()
                        .w_full()
                        .font(type_::BODY)
                        .color(theme.text_secondary),
                );
                if feed.last_error.is_none() {
                    empty.push(
                        text("有些源并非每天更新（例如 arXiv RSS 只在工作日发布），返回 0 条时这里会保持为空；有更新后会自动出现。")
                            .wrap()
                            .w_full()
                            .font(type_::LABEL)
                            .color(theme.text_secondary),
                    );
                }
                return empty;
            }
        }

        if let Some(err) = &state.error {
            return vec![
                text("无法加载订阅")
                    .wrap()
                    .w_full()
                    .font(TextStyle::new(22.0, 600.0))
                    .color(theme.text),
                text(err.clone())
                    .wrap_anywhere()
                    .w_full()
                    .font(type_::BODY)
                    .color(tok::accent(2, state.dark)),
                text("本地服务可能还没起来：等几秒按 r 重试；仍失败请查看数据目录下的 ui.log。")
                    .wrap()
                    .w_full()
                    .font(type_::LABEL)
                    .color(theme.text_secondary),
            ];
        }

        return vec![
            text("欢迎使用 suba")
                .wrap()
                .w_full()
                .font(TextStyle::new(26.0, 600.0))
                .color(theme.text),
            text("在顶部输入框粘贴站点 / Feed / 公众号文章链接后回车；也可以复制后按 a 订阅，或把 .opml 文件拖进窗口。按 ? 查看快捷键。")
                .wrap()
                .w_full()
                .font(TextStyle::new(15.0, 400.0).lh(24.0))
                .color(theme.text_secondary),
            text("批量导入 OPML：suba import subscriptions.opml")
                .wrap()
                .w_full()
                .font(type_::LABEL)
                .color(theme.text_secondary),
        ];
    };

    let meta = [
        // A single-article source is named after its only item; don't repeat it above the body.
        if item.feed_title == item.title {
            String::new()
        } else {
            item.feed_title.clone()
        },
        item.author.clone(),
        item.published_at
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");

    let mut els = vec![
        text(item.title.clone())
            .wrap()
            .selectable(true)
            .w_full()
            .font(TextStyle::new(22.0, 600.0).lh(30.0))
            .color(theme.text),
        text(meta)
            .wrap()
            .selectable(true)
            .w_full()
            .font(type_::LABEL)
            .color(theme.text_secondary),
    ];
    if !item.link.is_empty() {
        let link = item.link.clone();
        els.push(
            text(format!("{}    （点击或按 o 打开原文）", item.link))
                .wrap_anywhere()
                .selectable(true)
                .w_full()
                .font(type_::LABEL)
                .color(tok::accent(0, true))
                .on_press(move |_: &mut State| open_url(&link)),
        );
    }
    if state.blocks.is_empty() {
        els.push(
            text(html_to_text(&item.summary))
                .wrap()
                .selectable(true)
                .w_full()
                .font(TextStyle::new(14.5, 400.0).lh(23.0))
                .color(theme.text),
        );
    } else {
        for (index, block) in state.blocks.iter().enumerate() {
            match block {
                Block::Text(paragraph) => els.push(
                    text(paragraph.clone())
                        .wrap()
                        .selectable(true)
                        .w_full()
                        .font(TextStyle::new(14.5, 400.0).lh(23.0))
                        .color(theme.text),
                ),
                Block::Image(url) => els.push(image_block(state, theme, index, url)),
            }
        }
    }
    els
}

fn image_block(state: &State, theme: tok::Theme, index: usize, url: &str) -> El {
    let key = format!("image-{}-{index}", state.image_item.unwrap_or(0));
    let image_error = state
        .images
        .get(url)
        .is_some_and(|image| image.error().is_some());
    if let Some(image) = state.images.get(url).filter(|image| image.error().is_none()) {
        // Tracking pixels and separators would otherwise reserve a blank card.
        if image
            .size()
            .is_some_and(|[width, height]| width < 64 || height < 48)
        {
            return el().key(key);
        }
        // Only constrain the width: Rune takes the height from the image's own aspect ratio,
        // so tables and charts fill the column instead of sitting letterboxed in a fixed box.
        return el()
            .key(key)
            .w_full()
            .radius(6.0)
            .pixels(image.pixels());
    }
    let label = if state.image_failed.contains(url) || image_error {
        "图片加载失败 · 打开原文查看"
    } else {
        "图片加载中…"
    };
    col()
        .key(key)
        .w_full()
        .h(84.0)
        .padding(12.0)
        .radius(8.0)
        .fill(theme.card)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(theme.text_secondary),
        )
}

fn start_image_loads(state: &mut State) {
    let Some(wake) = state.wake.clone() else {
        return;
    };
    if state.image_cache.is_none() {
        return;
    }
    let urls: Vec<String> = state
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Image(url) => Some(url.clone()),
            Block::Text(_) => None,
        })
        .collect();
    for url in urls {
        if state.images.contains_key(&url) || !state.image_pending.insert(url.clone()) {
            continue;
        }
        let jobs = state.image_jobs.clone();
        let wake = wake.clone();
        std::thread::spawn(move || {
            let bytes = fetch_image(&url);
            if let Ok(mut queue) = jobs.lock() {
                queue.push((url, bytes));
            }
            wake();
        });
    }
}

fn fetch_image(url: &str) -> Option<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("suba-ui/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;
    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(content_type) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    {
        let content_type = content_type.to_ascii_lowercase();
        if !content_type.starts_with("image/")
            && !content_type.starts_with("application/octet-stream")
        {
            return None;
        }
    }
    if resp.content_length().is_some_and(|len| len > MAX_IMAGE_BYTES) {
        return None;
    }
    let mut bytes = Vec::new();
    resp.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    Some(bytes)
}

fn html_blocks(html: &str, link: &str) -> Vec<Block> {
    static IMG: OnceLock<regex::Regex> = OnceLock::new();
    static SRC: OnceLock<regex::Regex> = OnceLock::new();
    let img = IMG.get_or_init(|| regex::Regex::new(r"(?is)<img\b[^>]*>").expect("img regex"));
    let src = SRC.get_or_init(|| {
        regex::Regex::new(r#"(?i)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .expect("src regex")
    });
    let mut blocks = Vec::new();
    let mut images = 0usize;
    let mut last = 0usize;
    for tag in img.find_iter(html) {
        push_text_blocks(&mut blocks, &html[last..tag.start()]);
        last = tag.end();
        if images >= MAX_IMAGES || has_small_dimension(tag.as_str()) {
            continue;
        }
        let Some(captures) = src.captures(tag.as_str()) else {
            continue;
        };
        let value = captures
            .get(1)
            .or_else(|| captures.get(2))
            .or_else(|| captures.get(3))
            .map(|m| m.as_str())
            .unwrap_or_default();
        if let Some(url) = resolve_image_url(&decode_entities(value), link) {
            let duplicate = blocks
                .iter()
                .any(|block| matches!(block, Block::Image(existing) if existing == &url));
            if !duplicate {
                blocks.push(Block::Image(url));
                images += 1;
            }
        }
    }
    push_text_blocks(&mut blocks, &html[last..]);
    blocks
}

fn push_text_blocks(blocks: &mut Vec<Block>, html: &str) {
    for line in html_to_text(html).split('\n') {
        let line = line.trim();
        if !line.is_empty() {
            blocks.push(Block::Text(line.to_string()));
        }
    }
}

fn has_small_dimension(tag: &str) -> bool {
    static DIM: OnceLock<regex::Regex> = OnceLock::new();
    let dim = DIM.get_or_init(|| {
        regex::Regex::new(r#"(?i)\b(?:width|height)\s*=\s*["']?\s*(\d{1,4})"#).expect("dim regex")
    });
    dim.captures_iter(tag)
        .filter_map(|captures| captures.get(1))
        .any(|value| value.as_str().parse::<u32>().is_ok_and(|n| n <= 48))
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn resolve_image_url(src: &str, link: &str) -> Option<String> {
    let src = src.trim();
    if src.is_empty()
        || src.starts_with("data:")
        || src.starts_with("file:")
        || src.starts_with("javascript:")
    {
        return None;
    }
    let absolute = url::Url::parse(src)
        .ok()
        .or_else(|| url::Url::parse(link).ok()?.join(src).ok())?;
    matches!(absolute.scheme(), "http" | "https").then(|| absolute.to_string())
}

fn main() {
    rune::run(AppSpec::<State> {
        fonts: &[],
        families: (
            "Inter, Microsoft YaHei UI, PingFang SC, Noto Sans CJK SC",
            "ui-monospace",
        ),
        scenes: &[
            ("default", |_| {}),
            ("errors", |state: &mut State| {
                if let Some(feed) = state.feeds.get_mut(1) {
                    feed.last_error = Some("HTTP 503: upstream unavailable".to_string());
                    state.sel_feed = Some(feed.id);
                }
                state.notice = None;
            }),
        ],
        setup: Some(|state, wake| {
            state.image_cache = Some(ImageCache::new(wake.clone()));
            if let Ok(mut slot) = state.wake_slot.lock() {
                *slot = Some(wake.clone());
            }
            state.wake = Some(wake);
        }),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec {
            min_size: Some((900.0, 600.0)),
            ..AppSpec::new("suba", (1180.0, 760.0), State::init, view)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(blocks: &[Block]) -> Vec<&str> {
        blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text.as_str()),
                Block::Image(_) => None,
            })
            .collect()
    }

    fn images(blocks: &[Block]) -> Vec<&str> {
        blocks
            .iter()
            .filter_map(|block| match block {
                Block::Image(url) => Some(url.as_str()),
                Block::Text(_) => None,
            })
            .collect()
    }

    #[test]
    fn html_blocks_keeps_order_and_resolves_relative_images() {
        let html = r#"<p>hello</p><img src="/img/a.png"><p>world</p><img src='https://cdn.example.com/b.jpg'><img src="data:image/png;base64,AA">"#;
        let blocks = html_blocks(html, "https://example.com/post/1");
        assert_eq!(
            images(&blocks),
            vec![
                "https://example.com/img/a.png",
                "https://cdn.example.com/b.jpg"
            ]
        );
        let text = texts(&blocks).join(" ");
        assert!(text.contains("hello") && text.contains("world"), "{text:?}");
        assert!(
            blocks
                .iter()
                .position(|b| matches!(b, Block::Text(t) if t.contains("hello")))
                < blocks.iter().position(|b| matches!(b, Block::Image(_))),
            "text before the first image must stay before it"
        );
    }

    #[test]
    fn html_blocks_skips_icons_and_caps_images() {
        let html = r#"<img src="https://e.com/icon.png" width="16"><img src="https://e.com/1.png"><img src="https://e.com/2.png"><img src="https://e.com/3.png"><img src="https://e.com/4.png"><img src="https://e.com/5.png"><p>tail text</p>"#;
        let blocks = html_blocks(html, "https://e.com/");
        assert_eq!(images(&blocks).len(), MAX_IMAGES);
        assert!(
            texts(&blocks).join(" ").contains("tail text"),
            "text after the image cap must not be dropped"
        );
    }

    #[test]
    fn html_blocks_decodes_escaped_image_urls() {
        let html = r#"<p>text long enough to keep this paragraph in the block list</p><img src="https://cdn.example.com/a.png?wx_fmt=png&amp;from=appmsg">"#;
        let blocks = html_blocks(html, "https://example.com/post");
        assert_eq!(
            images(&blocks),
            vec!["https://cdn.example.com/a.png?wx_fmt=png&from=appmsg"]
        );
    }

    #[test]
    fn resolve_image_url_rejects_non_http() {
        assert_eq!(
            resolve_image_url("//cdn.example.com/a.png", "https://example.com/post"),
            Some("https://cdn.example.com/a.png".to_string())
        );
        assert_eq!(resolve_image_url("data:image/png;base64,AA", "https://e.com"), None);
        assert_eq!(resolve_image_url("javascript:alert(1)", "https://e.com"), None);
        assert_eq!(resolve_image_url("file:///C:/a.png", "https://e.com"), None);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod ui_tests {
    use super::*;
    use rune::{Env, Mods, PhysicalKeyCode, Runtime};

    fn runtime() -> Runtime<State> {
        Runtime::new(
            demo_state(),
            view,
            (1180.0, 760.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        )
    }

    fn key(rt: &mut Runtime<State>, key: Key, now: f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(now);
    }

    #[test]
    fn market_entry_stays_visible_with_many_feeds() {
        let mut state = demo_state();
        let base = state.feeds.clone();
        for index in 0..48 {
            let mut feed = base[index % base.len()].clone();
            feed.id = 100 + index as i64;
            feed.title = format!("Feed {index}");
            feed.folder_id = None;
            state.feeds.push(feed);
        }
        let mut rt = Runtime::new(
            state,
            view,
            (1180.0, 760.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(0.0);
        let (_, y) = rt
            .find("market-entry")
            .expect("market entry must be laid out");
        assert!(
            y > 0.0 && y < 760.0,
            "market entry must stay inside the window, got y={y}"
        );
    }

    #[test]
    fn clicking_the_command_bar_and_typing_searches() {
        let mut rt = runtime();
        rt.frame(0.0);

        let (x, y) = rt.find("command").expect("command bar");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);

        let mut now = 2.0 / 60.0;
        for ch in "one".chars() {
            key(&mut rt, Key::Text(ch.to_string()), now);
            now += 1.0 / 60.0;
        }
        key(&mut rt, Key::Enter, now);

        assert_eq!(
            rt.state.command.text, "one",
            "typing after clicking must reach the command bar"
        );
        assert!(
            rt.state.searching,
            "Enter must switch the list into search mode"
        );
        assert_eq!(rt.state.search_query, "one");
    }

    #[test]
    fn fetches_and_decodes_article_images() {
        use std::io::{Read, Write};

        let png: &[u8] = include_bytes!("../../../tests/fixtures/image.png");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let port = listener.local_addr().expect("local addr").port();
        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(png);
            }
        });

        let mut state = demo_state();
        state.items[0].content = format!(
            r#"<p>article with a picture</p><img src="http://127.0.0.1:{port}/image.png">"#
        );
        state.items[0].summary.clear();
        // No link: keeps the automatic full-text fetch out of this image test.
        state.items[0].link.clear();
        state.sel = 0;
        state.image_cache = Some(ImageCache::new(Arc::new(|| {})));
        state.wake = Some(Arc::new(|| {}));
        state.reader_item = None;
        state.refresh_reader();
        let url = state
            .blocks
            .iter()
            .find_map(|block| match block {
                Block::Image(url) => Some(url.clone()),
                Block::Text(_) => None,
            })
            .expect("image block");

        let mut rt = Runtime::new(
            state,
            view,
            (1180.0, 760.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.poll = Some(poll);

        let mut loaded = false;
        let mut now = 0.0;
        for _ in 0..120 {
            now += 0.05;
            rt.frame(now);
            if rt
                .state
                .images
                .get(&url)
                .and_then(|image| image.size())
                == Some([640, 360])
            {
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            loaded,
            "article image must be fetched and decoded (url={url}, pending={:?}, failed={:?})",
            rt.state.image_pending, rt.state.image_failed
        );
        server.join().ok();
    }

    #[test]
    fn dropping_an_opml_file_queues_an_import() {
        let mut rt = runtime();
        rt.frame(0.0);

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sample.opml");
        let at = Some((600.0, 400.0));
        rt.drag_files(vec![path.clone()], at);
        rt.frame(1.0 / 60.0);
        rt.drag_files_to(at);
        rt.frame(2.0 / 60.0);
        rt.drop_files(vec![path], at);
        rt.frame(3.0 / 60.0);

        assert!(
            rt.state
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("正在导入")),
            "drop must show the import notice, got {:?}",
            rt.state.notice
        );
    }
}
