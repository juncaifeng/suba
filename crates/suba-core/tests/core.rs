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

#[tokio::test]
async fn json_api_uses_its_recipe_instead_of_being_parsed_as_a_feed() {
    use std::io::{Read, Write};

    let dir = temp_dir();
    let core = suba_core::Core::open(&dir).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = r#"{"total_count":1,"incomplete_results":false,"items":[{"full_name":"rust-lang/rust","html_url":"https://github.com/rust-lang/rust","description":"Empowering everyone","owner":{"login":"rust-lang"},"pushed_at":"2026-12-01T00:00:00Z"}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let recipe = r#"{
        "id": "local-json",
        "title": "Local JSON API",
        "version": 1,
        "match": ["127.0.0.1"],
        "list": { "selector": "", "json_path": "items", "limit": 10 },
        "fields": {
            "title": { "json": "full_name" },
            "link": { "json": "html_url" },
            "guid": { "json": "html_url" },
            "content": { "json": "description" }
        }
    }"#;
    std::fs::write(core.recipes_dir().join("local-json.json"), recipe).unwrap();

    let feed = suba_core::ops::add_url(
        &core,
        &format!("http://{addr}/search?q=rust"),
        None,
        None,
        None,
    )
    .await
    .expect("a JSON API with a matching recipe must subscribe");
    assert_eq!(feed.kind, "recipe");
    assert_eq!(feed.recipe_id.as_deref(), Some("local-json"));
    let items = core
        .store
        .list_items(&suba_core::model::ItemFilter {
            feed_id: Some(feed.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "rust-lang/rust");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bundled_recipes_presets_and_manifest_are_consistent() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recipes = suba_core::recipe::load_all(&root.join("recipes")).unwrap();
    for id in [
        "anthropic-news",
        "kimi-news",
        "cohere-blog",
        "stability-news",
        "deepseek-news",
    ] {
        assert!(
            recipes.iter().any(|recipe| recipe.id == id),
            "missing bundled recipe {id}"
        );
    }

    let presets = suba_core::preset::load_all(&root.join("presets")).unwrap();
    for id in ["ai-labs", "ai-industry"] {
        assert!(
            presets.iter().any(|preset| preset.id == id),
            "missing bundled preset {id}"
        );
    }
    for preset in &presets {
        assert!(!preset.sources.is_empty(), "preset {} is empty", preset.id);
        for source in &preset.sources {
            if let Some(recipe_id) = &source.recipe_id {
                assert!(
                    recipes.iter().any(|recipe| &recipe.id == recipe_id),
                    "preset {} references unknown recipe {recipe_id}",
                    preset.id
                );
            }
        }
    }

    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("recipes").join("manifest.json")).unwrap(),
    )
    .unwrap();
    for entry in manifest["recipes"].as_array().unwrap() {
        let id = entry["id"].as_str().unwrap();
        let file = entry["url"].as_str().unwrap();
        let bytes = std::fs::read(root.join("recipes").join(file)).unwrap();
        assert_eq!(
            entry["sha256"].as_str().unwrap(),
            suba_core::util::sha256_hex(&bytes),
            "manifest sha256 mismatch for {id} ({file})"
        );
    }
}

#[tokio::test]
async fn wechat_article_is_kept_as_a_single_item_source() {
    use std::io::{Read, Write};

    let dir = temp_dir();
    let core = suba_core::Core::open(&dir).unwrap();

    let page = r#"<html><head>
        <meta property="og:title" content="测试公众号文章">
        <meta name="author" content="测试号">
        </head><body>
        <h1 id="activity-name"><span class="js_title_inner">测试公众号文章</span></h1>
        <a id="js_name">测试号</a>
        <em id="publish_time"></em>
        <script>var createTime = '2026-12-13 16:04';</script>
        <div id="js_content">
          <p>第一段：公众号文章没有公开的 RSS 列表，但每一篇文章页面都是完整可读的文档，可以按单篇订阅保存下来；保存后正文、作者、发布时间都会写进本地数据库，离线也能继续阅读，图片也会按原文顺序保留下来。</p>
          <img data-src="/pic.png" width="800" height="400">
          <p>第二段：正文提取会保留段落与图片，图片的 data-src 会解析成绝对地址，阅读时按原始比例铺满正文宽度；页面里的导航、版权、脚本和页脚不会混进正文，避免把无关文字也存成本地文章内容。</p>
          <p>第三段：再次刷新同一个链接会按 URL 去重，不会重复插入文章；如果原文更新，正文会重新抓取并保留本地副本，所以把公众号文章当作单篇订阅源后，仍然可以手动刷新获取最新的修订版本。</p>
          <p>第四段：这篇测试页面故意写得更长一些，用来保证正文提取的阈值能够通过，并验证多段文字按原顺序保存、图片位于段落之间，而页脚与导航不会混入。</p>
          <p>第五段：单个页面被保存为订阅源后，侧栏会显示文章标题而不是公众号名称；打开文章即可看到完整正文与图片，刷新时按 URL 识别为同一篇，不会在列表中产生重复条目。</p>
        </div>
        <footer><p>页面底部的版权与导航不应进入正文。</p></footer>
        </body></html>"#;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let read = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..read]).to_ascii_lowercase();
            // WeChat serves a verification page to bare bots; the article fetch must carry a
            // browser-compatible UA (still naming suba).
            if !request.contains("user-agent: mozilla/5.0") {
                let body = "环境异常，请完成验证";
                let response = format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                continue;
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                page.len(),
                page
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let feed = suba_core::ops::add_article(&core, &format!("http://{addr}/s/test"), None, None)
        .await
        .expect("article subscription");
    assert_eq!(feed.kind, "article");
    assert_eq!(feed.title, "测试公众号文章");
    assert!(feed.folder_id.is_some(), "imports default to a folder");
    assert!(
        core.store
            .list_folders()
            .unwrap()
            .iter()
            .any(|folder| folder.name == "公众号文章"),
        "the default article folder must exist"
    );

    let items = core
        .store
        .list_items(&suba_core::model::ItemFilter {
            feed_id: Some(feed.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].author, "测试号");
    assert!(
        items[0].content.contains("第一段"),
        "body text must be kept"
    );
    assert!(
        items[0]
            .content
            .contains(&format!("http://{addr}/pic.png")),
        "data-src images must become absolute src: {}",
        items[0].content
    );
    assert!(
        !items[0].content.contains("版权与导航"),
        "footer text must stay out"
    );
    assert_eq!(
        items[0]
            .published_at
            .unwrap()
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        "2026-12-13 08:04",
        "WeChat's Beijing createTime is stored as UTC"
    );

    let inserted = suba_core::ops::refresh_feed(&core, feed.id).await.unwrap();
    assert_eq!(inserted, 0, "refreshing the same URL must dedupe");
    assert_eq!(
        core.store
            .list_items(&suba_core::model::ItemFilter {
                feed_id: Some(feed.id),
                ..Default::default()
            })
            .unwrap()
            .len(),
        1
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn installs_a_preset_bundle_and_keeps_going_after_one_failure() {
    use std::io::{Read, Write};

    let dir = temp_dir();
    let core = suba_core::Core::open(&dir).unwrap();

    let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Preset feed</title>
        <item><title>Preset item</title><link>https://example.test/1</link><guid>p1</guid>
        <description>hello</description></item></channel></rss>"#;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let (status, content_type, body) = if String::from_utf8_lossy(&buf).contains("/feed") {
                ("200 OK", "application/rss+xml", rss)
            } else {
                ("500 Internal Server Error", "text/plain", "down")
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let preset = format!(
        r#"{{"id":"test-bundle","title":"Test","sources":[
            {{"title":"Good","url":"http://{addr}/feed"}},
            {{"title":"Bad","url":"http://127.0.0.1:9/down"}}
        ]}}"#
    );
    std::fs::write(core.presets_dir().join("test-bundle.json"), preset).unwrap();

    let result = suba_core::ops::install_preset(&core, "test-bundle")
        .await
        .unwrap();
    assert_eq!(result.added, 1);
    assert_eq!(result.failed.len(), 1);
    assert!(result.failed[0].url.ends_with("/down"));
    assert_eq!(core.store.list_feeds().unwrap().len(), 1);

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn fetch_fulltext_caches_the_article_body() {
    use std::io::{Read, Write};

    let dir = temp_dir();
    let core = suba_core::Core::open(&dir).unwrap();

    let body = r#"<html><body>
        <nav><p>Home About Sign in and other navigation links</p></nav>
        <article>
          <h1>Full text fixture</h1>
          <p>The feed only carried a teaser, so the reader must fetch the linked page and keep the
             article paragraphs in the local store for reading offline.</p>
          <img src="/hero.png" width="900" height="500">
          <p>This second paragraph exists mainly to exceed the extraction threshold and to check
             that relative image URLs are resolved against the article URL.</p>
          <p>Third paragraph: the original page also contains navigation and footer text which the
             extractor must ignore; only the article container is kept.</p>
        </article>
        <footer><p>Footer boilerplate that must never show up in the reader.</p></footer>
    </body></html>"#;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let feed_id = core
        .store
        .ensure_feed("https://example.test/feed", Some("Fixture"), None, None, None, None)
        .unwrap();
    let item = suba_core::model::NewItem {
        guid: "fulltext-1".into(),
        title: "Full text fixture".into(),
        link: format!("http://{addr}/essay"),
        author: String::new(),
        summary: "teaser".into(),
        content: "Read on Example".into(),
        published_at: None,
    };
    core.store.insert_items(feed_id, &[item], 0).unwrap();
    let id = core
        .store
        .list_items(&suba_core::model::ItemFilter {
            feed_id: Some(feed_id),
            ..Default::default()
        })
        .unwrap()[0]
        .id;

    let fetched = suba_core::ops::fetch_fulltext(&core, id).await.unwrap();
    assert!(fetched.content.contains("article paragraphs"));
    assert!(fetched.content.contains(&format!("http://{addr}/hero.png")));
    assert!(!fetched.content.contains("Sign in"));
    assert!(!fetched.content.contains("boilerplate"));

    let stored = core.store.get_item(id).unwrap();
    assert_eq!(stored.content, fetched.content, "the body must be cached");

    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn failed_refresh_keeps_last_success_and_records_the_reason() {
    use std::io::{Read, Write};

    let dir = temp_dir();
    let core = suba_core::Core::open(&dir).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = "upstream exploded";
            let response = format!(
                "HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let id = core
        .store
        .ensure_feed(
            &format!("http://{addr}/rss"),
            Some("Broken"),
            None,
            None,
            None,
            None,
        )
        .unwrap();
    assert!(core.store.get_feed(id).unwrap().last_fetch.is_none());

    let err = suba_core::ops::refresh_feed(&core, id).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("500"),
        "the CLI/API error must keep the HTTP status: {err:#}"
    );

    let feed = core.store.get_feed(id).unwrap();
    let recorded = feed.last_error.expect("a failed fetch must be recorded");
    assert!(
        recorded.contains("500"),
        "last_error should carry the status, got {recorded:?}"
    );
    assert!(
        feed.last_fetch.is_none(),
        "last_fetch must keep the last successful sync, not the failure"
    );

    std::fs::remove_dir_all(&dir).ok();
}

