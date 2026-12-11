use std::io::{Read, Write};

use chrono::Utc;
use suba_core::feed;
use suba_core::model::Feed;

const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
  <channel>
    <title>Fixture</title>
    <link>http://example.test/</link>
    <description>fixture</description>
    <item>
      <title>First</title>
      <link>http://example.test/1</link>
      <guid>first</guid>
      <description>hello one</description>
      <pubDate>Wed, 10 Dec 2026 10:00:00 GMT</pubDate>
    </item>
    <item>
      <title>Second</title>
      <link>http://example.test/2</link>
      <guid>second</guid>
      <description>hello two</description>
    </item>
  </channel>
</rss>"#;

#[tokio::test]
async fn fetches_and_parses_rss() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/rss+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                RSS.len(),
                RSS
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    let client = reqwest::Client::new();
    let feed = Feed {
        id: 1,
        title: "Fixture".into(),
        url: format!("http://{addr}/rss"),
        site_url: Some(format!("http://{addr}/")),
        kind: "feed".into(),
        recipe_id: None,
        config: serde_json::json!({}),
        folder_id: None,
        interval_min: 30,
        max_items: 0,
        last_fetch: None,
        last_error: None,
        unread: 0,
        created_at: Utc::now(),
        etag: None,
        last_modified: None,
    };

    let outcome = feed::fetch(&client, &feed).await.unwrap();
    assert_eq!(outcome.items.len(), 2);
    assert_eq!(outcome.items[0].title, "First");
    assert_eq!(outcome.items[0].link, "http://example.test/1");
    assert!(outcome.items[0].published_at.is_some());
    assert_eq!(outcome.site_url.as_deref(), Some("http://example.test/"));
}
