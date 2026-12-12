use std::sync::atomic::{AtomicUsize, Ordering};

use suba_core::model::{ItemFilter, ItemPatch, NewFeed, NewItem};
use suba_core::{opml, recipe, store::Store};

static TEST_DIRS: AtomicUsize = AtomicUsize::new(0);

fn temp_dir() -> std::path::PathBuf {
    let seq = TEST_DIRS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("suba-test-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn feeds_items_opml_and_retention() {
    let dir = temp_dir();
    let store = Store::open(&dir.join("suba.db")).unwrap();

    let feed_id = store
        .ensure_feed(
            "https://example.com/feed.xml",
            Some("Example"),
            Some("Tech"),
            None,
            None,
            Some("https://example.com"),
        )
        .unwrap();

    let items: Vec<NewItem> = (0..3)
        .map(|i| NewItem {
            guid: format!("guid-{i}"),
            title: format!("Post {i}"),
            link: format!("https://example.com/{i}"),
            author: "Ada".into(),
            summary: format!("summary {i}"),
            content: format!("<p>body {i}</p>"),
            published_at: None,
        })
        .collect();

    assert_eq!(store.insert_items(feed_id, &items, 0).unwrap(), 3);
    // Same guids again: nothing new.
    assert_eq!(store.insert_items(feed_id, &items, 0).unwrap(), 0);

    let unread = store
        .list_items(&ItemFilter {
            unread: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(unread.len(), 3);
    assert_eq!(store.unread_count().unwrap(), 3);

    store
        .patch_item(
            unread[0].id,
            &ItemPatch {
                read: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(store.unread_count().unwrap(), 2);

    // Retention keeps only the newest two rows.
    store.insert_items(feed_id, &items, 2).unwrap();
    assert_eq!(store.stats().unwrap().items, 2);

    let feeds = store.list_feeds().unwrap();
    let folders = store.list_folders().unwrap();
    assert_eq!(feeds.len(), 1);
    assert_eq!(folders.len(), 1);

    let xml = opml::build("test", &opml::from_db(&feeds, &folders)).unwrap();
    let parsed = opml::parse(xml.as_bytes()).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].xml_url, "https://example.com/feed.xml");
    assert_eq!(parsed[0].folder.as_deref(), Some("Tech"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn recipe_extracts_absolute_links() {
    let page = recipe::Fetched {
        body: r#"<html><body>
            <article class="post"><h2><a href="/a">First</a></h2><span class="by">Ada</span></article>
            <article class="post"><h2><a href="https://other.test/b">Second</a></h2><span class="by">Bob</span></article>
        </body></html>"#
            .into(),
        content_type: "text/html".into(),
        final_url: "https://example.com/list".into(),
    };
    let recipe: recipe::Recipe = serde_json::from_value(serde_json::json!({
        "id": "test",
        "title": "Test",
        "list": { "selector": "article.post" },
        "fields": {
            "title": { "selector": "h2 a" },
            "link": { "selector": "h2 a", "attr": "href", "abs": true },
            "guid": { "selector": "h2 a", "attr": "href", "abs": true },
            "author": { "selector": ".by" }
        }
    }))
    .unwrap();

    let items = recipe::collect_html(&recipe, &page, "https://example.com/list").unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].link, "https://example.com/a");
    assert_eq!(items[1].link, "https://other.test/b");
    assert_eq!(items[0].author, "Ada");
}

#[test]
fn recipe_extracts_json_api() {
    let page = recipe::Fetched {
        body: r#"{"items":[
            {"name":"Alpha","url":"https://api.test/a","desc":"first"},
            {"name":"Beta","url":"https://api.test/b","desc":"second"}
        ]}"#
        .into(),
        content_type: "application/json".into(),
        final_url: "https://api.test/".into(),
    };
    let recipe: recipe::Recipe = serde_json::from_value(serde_json::json!({
        "id": "json-demo",
        "title": "JSON demo",
        "list": { "selector": "", "json_path": "items" },
        "fields": {
            "title": { "json": "name" },
            "link": { "json": "url" },
            "content": { "json": "desc" }
        }
    }))
    .unwrap();

    let items = recipe::collect_json(&recipe, &page).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title, "Alpha");
    assert_eq!(items[0].link, "https://api.test/a");
    assert_eq!(items[1].content, "second");
}

#[test]
fn re_adding_without_a_title_keeps_the_existing_name() {
    let dir = temp_dir();
    let store = Store::open(&dir.join("suba.db")).unwrap();
    let url = "https://example.com/feed.xml";
    let id = store
        .ensure_feed(url, Some("Publisher name"), None, None, None, None)
        .unwrap();

    // Discovery falls back to the host for a bare URL; that must not rename the feed.
    let readded = store
        .add_feed(&NewFeed {
            url: url.to_string(),
            title: None,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(readded.id, id);
    assert_eq!(readded.title, "Publisher name");

    // An explicit title still wins.
    let renamed = store
        .add_feed(&NewFeed {
            url: url.to_string(),
            title: Some("Renamed".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(renamed.title, "Renamed");

    std::fs::remove_dir_all(&dir).ok();
}
