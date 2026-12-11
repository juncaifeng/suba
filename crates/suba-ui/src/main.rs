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
use suba_core::model::{Feed, Item, ItemFilter, ItemPatch};
use suba_core::util::html_to_text;

const BASE: &str = "http://127.0.0.1:7788";

#[derive(Default, Clone)]
struct Snapshot {
    rev: u64,
    feeds: Vec<Feed>,
    items: Vec<Item>,
    error: Option<String>,
}

#[derive(Clone)]
enum Action {
    Reload(Option<i64>),
    Refresh,
    MarkRead(i64),
    Star(i64),
}

struct State {
    client: Client,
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
}

impl State {
    fn init() -> Self {
        let data_dir = suba_core::default_data_dir();
        ensure_server();
        let token = std::fs::read_to_string(data_dir.join("token"))
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        let client = Client::new(BASE, token).unwrap_or_else(|_| {
            Client::new(BASE, "").expect("http client")
        });

        let (feeds, items, error) = load(&client, None);
        let mut state = Self {
            client,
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
    wake: &Option<Waker>,
) {
    if let Ok(mut snapshot) = shared.lock() {
        snapshot.rev += 1;
        snapshot.feeds = feeds;
        snapshot.items = items;
        snapshot.error = error;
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
            publish(&shared, feeds, items, error, &wake);
        }
        Action::Refresh => {
            if let Ok(feeds) = client.feeds() {
                for feed in feeds {
                    let _ = client.refresh_feed(feed.id);
                }
            }
            let (feeds, items, error) = load(&client, current_feed);
            publish(&shared, feeds, items, error, &wake);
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
            publish(&shared, feeds, items, error, &wake);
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
        spawn_action(state, action);
    }

    let mut changed = false;
    if let Ok(snapshot) = state.shared.lock() {
        if snapshot.rev > state.applied {
            state.applied = snapshot.rev;
            state.feeds = snapshot.feeds.clone();
            state.items = snapshot.items.clone();
            state.error = snapshot.error.clone();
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

fn on_key(state: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    let down = matches!(&event.key, Key::Down)
        || matches!(&event.key, Key::Text(t) if t.as_str() == "j");
    let up = matches!(&event.key, Key::Up)
        || matches!(&event.key, Key::Text(t) if t.as_str() == "k");

    if down {
        if !state.items.is_empty() {
            state.sel = (state.sel + 1).min(state.items.len() - 1);
            state.refresh_reader();
            if state.items.get(state.sel).map(|item| !item.read).unwrap_or(false) {
                mark_selected(state);
            }
        }
        return true;
    }
    if up {
        if !state.items.is_empty() {
            state.sel = state.sel.saturating_sub(1);
            state.refresh_reader();
        }
        return true;
    }
    match &event.key {
        Key::Enter => {
            mark_selected(state);
            true
        }
        Key::Text(t) if t.as_str() == "r" => {
            state.pending = Some(Action::Refresh);
            true
        }
        Key::Text(t) if t.as_str() == "s" => {
            if let Some(item) = state.items.get(state.sel) {
                let id = item.id;
                state.pending = Some(Action::Star(id));
            }
            true
        }
        _ => false,
    }
}

fn view(state: &State, _cx: &mut Cx<State>) -> El {
    let theme = tok::theme(true);
    let accent = tok::accent(0, true);

    let sidebar = col()
        .w(220.0)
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
        .children(match &state.error {
            Some(err) => vec![text(err.clone())
                .font(type_::LABEL)
                .color(tok::accent(2, true))],
            None => Vec::new(),
        });

    let list = col()
        .w(380.0)
        .h_full()
        .gap(2.0)
        .padding(8.0)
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

    let reader = col()
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .padding(28.0)
        .gap(10.0)
        .fill(theme.bg)
        .scroll(ScrollSpec::default())
        .children(reader_content(state, theme));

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
        .w_full()
        .padding(8.0)
        .radius(6.0)
        .fill(if selected { theme.hover } else { theme.card })
        .child(text(label).font(type_::BODY).color(theme.text))
        .on_press(move |s: &mut State| {
            s.sel_feed = id;
            s.sel = 0;
            s.pending = Some(Action::Reload(id));
        })
}

fn reader_content(state: &State, theme: tok::Theme) -> Vec<El> {
    let Some(item) = state.items.get(state.sel) else {
        return vec![
            text("订阅还空着。用 suba add 或 suba import 添加第一个源。")
                .font(type_::BODY)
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
            text(item.link.clone())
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
