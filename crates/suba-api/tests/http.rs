use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use suba_core::model::Feed;
use tower::ServiceExt;

#[tokio::test]
async fn health_is_open_and_feeds_require_token() {
    let dir = std::env::temp_dir().join(format!("suba-api-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = suba_core::Core::open(&dir).unwrap();
    core.store
        .ensure_feed(
            "https://example.com/feed.xml",
            Some("Example"),
            None,
            None,
            None,
            Some("https://example.com"),
        )
        .unwrap();

    let token = "0123456789abcdef0123456789abcdef".to_string();
    let app = suba_api::router(core, Arc::new(token.clone()));

    let health = app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    let unauthorized = app
        .clone()
        .oneshot(Request::get("/api/v1/feeds").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let authorized = app
        .oneshot(
            Request::get("/api/v1/feeds")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(authorized.status(), StatusCode::OK);

    let body = authorized.into_body().collect().await.unwrap().to_bytes();
    let feeds: Vec<Feed> = serde_json::from_slice(&body).unwrap();
    assert_eq!(feeds.len(), 1);
    assert_eq!(feeds[0].title, "Example");

    let _ = std::fs::remove_dir_all(&dir);
}
