//! suba desktop UI, built on Rune (GPU, no Chromium).
//!
//! The UI is a thin client: it starts the local API in-process when one is not
//! already running, then reads and writes only through suba-client.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, Key, KeyEvent, ScrollSpec, TextStyle, Tx, Waker, col, el, row, text};
use suba_client::Client;
use suba_core::model::{Feed, Item, ItemFilter, ItemPatch, NewFeed};
use suba_core::util::html_to_text;

const BASE: &str = "http://127.0.0.1:7788";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Clone)]
struct Snapshot {
    rev: u64,
    feeds: Vec<Feed>,
    items: Vec<Item>,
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
    DeleteFeed(i64),
    MarkAllRead(Option<i64>),
}

impl Action {
    fn publishes(&self) -> bool {
        matches!(
            self,
            Action::Reload(_)
                | Action::Refresh(_)
                | Action::AddUrl(_)
                | Action::DeleteFeed(_)
                | Action::MarkAllRead(_)
        )
    }
}

struct State {
    client: Client,
    base: String,
    shared: Arc<Mutex<Snapshot>>,
    applied: u64,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    sel_feed: Option<i64>,
    sel: usize,
    paragraphs: Vec<String>,
    reader_item: Option<i64>,
    wake: Option<Waker>,
    pending: Option<Action>,
    error: Option<String>,
    notice: Option<String>,
    busy: bool,
    help: bool,
    confirm_delete: Option<i64>,
}

impl State {
    fn init() -> Self {
        let base = std::env::var("SUBA_URL").unwrap_or_else(|_| BASE.to_string());
        let local = base == BASE || base.contains("127.0.0.1") || base.contains("localhost");
        if local {
            ensure_server();
        }
        let token = std::env::var("SUBA_TOKEN")
            .ok()
            .or_else(|| {
                std::fs::read_to_string(suba_core::default_data_dir().join("token"))
                    .ok()
                    .map(|t| t.trim().to_string())
            })
            .unwrap_or_default();
        let client = Client::new(&base, token)
            .unwrap_or_else(|_| Client::new(&base, "").expect("http client"));

        let (feeds, items, error) = load(&client, None);
        let mut state = Self {
            client,
            base,
            shared: Arc::new(Mutex::new(Snapshot::default())),
            applied: 0,
            feeds,
            items,
            sel_feed: None,
            sel: 0,
            paragraphs: Vec::new(),
            reader_item: None,
            wake: None,
            pending: None,
            error,
            notice: None,
            busy: false,
            help: false,
            confirm_delete: None,
        };
        state.refresh_reader();
        state
    }

    fn refresh_reader(&mut self) {
        let Some(id) = self.items.get(self.sel).map(|item| item.id) else {
            self.paragraphs.clear();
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
            html_to_text(&item.content)
        };
        self.paragraphs = body
            .split('\n')
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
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

fn load(client: &Client, feed_id: Option<i64>) -> (Vec<Feed>, Vec<Item>, Option<String>) {
    let feeds = match client.feeds() {
        Ok(feeds) => feeds,
        Err(err) => return (Vec::new(), Vec::new(), Some(err.to_string())),
    };
    let filter = ItemFilter {
        feed_id,
        limit: Some(200),
        ..Default::default()
    };
    match client.items(&filter) {
        Ok(items) => (feeds, items, None),
        Err(err) => (feeds, Vec::new(), Some(err.to_string())),
    }
}

fn publish(
    shared: &Arc<Mutex<Snapshot>>,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    error: Option<String>,
    notice: Option<String>,
    wake: &Option<Waker>,
) {
    if let Ok(mut snapshot) = shared.lock() {
        snapshot.rev += 1;
        snapshot.feeds = feeds;
        snapshot.items = items;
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

    std::thread::spawn(move || match action {
        Action::Reload(feed) => {
            let (feeds, items, error) = load(&client, feed);
            publish(&shared, feeds, items, error, None, &wake);
        }
        Action::Refresh(scope) => {
            if let Some(id) = scope {
                let _ = client.refresh_feed(id);
            } else if let Ok(feeds) = client.feeds() {
                for feed in feeds {
                    let _ = client.refresh_feed(feed.id);
                }
            }
            let (feeds, items, error) = load(&client, scope.or(current_feed));
            publish(
                &shared,
                feeds,
                items,
                error,
                Some("刷新完成".to_string()),
                &wake,
            );
        }
        Action::AddUrl(url) => match client.add_feed(&NewFeed {
            url: url.clone(),
            ..Default::default()
        }) {
            Ok(feed) => {
                let (feeds, items, error) = load(&client, current_feed);
                publish(
                    &shared,
                    feeds,
                    items,
                    error,
                    Some(format!("已订阅 {}", feed.title)),
                    &wake,
                );
            }
            Err(err) => {
                let (feeds, items, error) = load(&client, current_feed);
                publish(
                    &shared,
                    feeds,
                    items,
                    error.or(Some(format!("订阅失败：{err}"))),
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
            let (feeds, items, error) = load(&client, filter);
            publish(
                &shared,
                feeds,
                items,
                error,
                Some("已删除订阅".to_string()),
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
            let (feeds, items, error) = load(&client, current_feed);
            publish(
                &shared,
                feeds,
                items,
                error,
                Some("已全部标记为已读".to_string()),
                &wake,
            );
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
            let (feeds, items, error) = load(&client, current_feed);
            publish(
                &shared,
                feeds,
                items,
                error,
                Some(if star {
                    "已加星标".to_string()
                } else {
                    "已取消星标".to_string()
                }),
                &wake,
            );
        }
    });
}

fn ensure_server() {
    if probe() {
        return;
    }
    let data_dir = suba_core::default_data_dir();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(err) => {
                eprintln!("suba-ui: build runtime: {err}");
                return;
            }
        };
        runtime.block_on(async move {
            match suba_core::Core::open(&data_dir) {
                Ok(core) => {
                    suba_core::scheduler::spawn(core.clone());
                    if let Err(err) = suba_api::serve(core, "127.0.0.1:7788").await {
                        eprintln!("suba-ui: serve: {err}");
                    }
                }
                Err(err) => eprintln!("suba-ui: open core: {err}"),
            }
        });
    });
    for _ in 0..120 {
        if probe() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn probe() -> bool {
    reqwest::blocking::get(format!("{BASE}/health"))
        .map(|resp| resp.status().is_success())
        .unwrap_or(false)
}

fn poll(state: &mut State, _now: f64, _tx: &mut Tx) -> bool {
    if let Some(action) = state.pending.take() {
        if action.publishes() {
            state.busy = true;
        }
        spawn_action(state, action);
    }

    let mut changed = false;
    if let Ok(snapshot) = state.shared.lock() {
        if snapshot.rev > state.applied {
            state.applied = snapshot.rev;
            state.feeds = snapshot.feeds.clone();
            state.items = snapshot.items.clone();
            state.error = snapshot.error.clone();
            state.notice = snapshot.notice.clone();
            state.busy = false;
            if state.sel >= state.items.len() {
                state.sel = state.items.len().saturating_sub(1);
            }
            changed = true;
        }
    }
    if changed {
        state.refresh_reader();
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

fn view(state: &State, _cx: &mut Cx<State>) -> El {
    let theme = tok::theme(true);
    let accent = tok::accent(0, true);

    let footer = match (&state.error, &state.notice) {
        (Some(err), _) => text(err.clone())
            .font(type_::LABEL)
            .color(tok::accent(2, true)),
        (None, Some(notice)) => text(notice.clone()).font(type_::LABEL).color(theme.text_secondary),
        (None, None) => text(format!("v{VERSION}  ·  a 订阅  ? 帮助"))
            .font(type_::LABEL)
            .color(theme.text_secondary),
    };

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
        .child(feed_row(
            state,
            None,
            "全部",
            state.feeds.iter().map(|feed| feed.unread).sum(),
            theme,
        ))
        .children(state.feeds.iter().map(|feed| {
            feed_row(
                state,
                Some(feed.id),
                feed.title.as_str(),
                feed.unread,
                theme,
            )
        }))
        .child(el().grow(1.0))
        .child(el().w_full().h(1.0).fill(theme.separator))
        .child(footer);

    let list_header = row()
        .w_full()
        .justify_between()
        .padding(8.0)
        .gap(8.0)
        .child(
            text(state.selected_feed_title())
                .font(type_::TITLE)
                .color(theme.text),
        )
        .child(
            text(if state.busy {
                "刷新中…".to_string()
            } else {
                format!("{} 篇", state.items.len())
            })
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
                .map(|t| t.format("%m-%d %H:%M").to_string())
                .unwrap_or_default();
            let selected = index == state.sel;
            let mut entry = col()
                .key(format!("item-{}", item.id))
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(if selected { theme.hover } else { theme.bg })
                .child(
                    text(item.title.clone())
                        .font(type_::BODY)
                        .color(if item.read {
                            theme.text_secondary
                        } else {
                            theme.text
                        }),
                )
                .child(
                    text(format!("{}  ·  {}", item.feed_title, when))
                        .font(type_::LABEL)
                        .color(theme.text_secondary),
                );
            if !item.read {
                entry = entry.child(text("未读").font(type_::LABEL).color(accent));
            }
            entry.on_press(move |s: &mut State| {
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

    let reader_key = state
        .items
        .get(state.sel)
        .map(|item| format!("reader-{}", item.id))
        .unwrap_or_else(|| "reader-empty".to_string());
    let reader = col()
        .key(reader_key)
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .padding(28.0)
        .gap(10.0)
        .fill(theme.bg)
        .scroll(ScrollSpec::default())
        .children(if state.help {
            help_content(theme, state.base.as_str())
        } else {
            reader_content(state, theme)
        });

    row()
        .w_full()
        .h_full()
        .fill(theme.bg)
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(theme.separator))
        .child(list)
        .child(el().w(1.0).h_full().fill(theme.separator))
        .child(reader)
}

fn feed_row(state: &State, id: Option<i64>, title: &str, unread: i64, theme: tok::Theme) -> El {
    let selected = state.sel_feed == id;
    let label = if unread > 0 {
        format!("{title}  ({unread})")
    } else {
        title.to_string()
    };
    col()
        .key(format!("feed-{}", id.map(|v| v.to_string()).unwrap_or_else(|| "all".into())))
        .w_full()
        .padding(8.0)
        .radius(6.0)
        .fill(if selected { theme.hover } else { theme.card })
        .child(text(label).font(type_::BODY).color(theme.text))
        .on_press(move |s: &mut State| {
            s.sel_feed = id;
            s.sel = 0;
            s.help = false;
            s.confirm_delete = None;
            s.pending = Some(Action::Reload(id));
        })
}

fn help_content(theme: tok::Theme, base: &str) -> Vec<El> {
    let rows = [
        ("a", "从剪贴板订阅（复制站点或 Feed 链接）"),
        ("j / k ↓ / ↑", "在文章间移动"),
        ("Enter", "标记已读"),
        ("s", "星标 / 取消星标"),
        ("o", "在浏览器打开原文"),
        ("r", "刷新当前源（未选源则全部）"),
        ("A", "当前源全部已读"),
        ("x x", "删除当前订阅源（按两次）"),
        ("? / h", "显示 / 关闭本帮助"),
        ("Esc", "关闭提示"),
    ];
    let mut els = vec![
        text("快捷键").font(TextStyle::new(22.0, 600.0)).color(theme.text),
        text(format!("API: {base}"))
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
                        .font(TextStyle::new(14.0, 400.0).lh(22.0))
                        .color(theme.text),
                ),
        );
    }
    els
}

fn reader_content(state: &State, theme: tok::Theme) -> Vec<El> {
    let Some(item) = state.items.get(state.sel) else {
        return vec![
            text("欢迎使用 suba").font(TextStyle::new(26.0, 600.0)).color(theme.text),
            text("复制一个网站或 Feed 地址，按 a 订阅。也可以按 ? 查看快捷键。")
                .font(TextStyle::new(15.0, 400.0).lh(24.0))
                .color(theme.text_secondary),
            text("批量导入 OPML：suba import subscriptions.opml")
                .font(type_::LABEL)
                .color(theme.text_secondary),
        ];
    };

    let meta = [
        item.feed_title.clone(),
        item.author.clone(),
        item.published_at
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");

    let mut els = vec![
        text(item.title.clone())
            .font(TextStyle::new(22.0, 600.0).lh(30.0))
            .color(theme.text),
        text(meta).font(type_::LABEL).color(theme.text_secondary),
    ];
    if !item.link.is_empty() {
        els.push(
            text(format!("{}    （o 打开原文）", item.link))
                .font(type_::LABEL)
                .color(tok::accent(0, true)),
        );
    }
    if state.paragraphs.is_empty() {
        els.push(
            text(item.summary.clone())
                .font(TextStyle::new(14.5, 400.0).lh(23.0))
                .color(theme.text),
        );
    } else {
        els.extend(state.paragraphs.iter().map(|paragraph| {
            text(paragraph.clone())
                .font(TextStyle::new(14.5, 400.0).lh(23.0))
                .color(theme.text)
        }));
    }
    els
}

fn main() {
    rune::run(AppSpec::<State> {
        fonts: &[],
        families: (
            "Inter, Microsoft YaHei UI, PingFang SC, Noto Sans CJK SC",
            "ui-monospace",
        ),
        scenes: &[("default", |_| {})],
        setup: Some(|state, wake| {
            state.wake = Some(wake);
        }),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("suba", (1180.0, 760.0), State::init, view)
    });
}
