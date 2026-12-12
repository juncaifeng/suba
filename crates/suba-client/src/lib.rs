//! Typed HTTP client shared by the CLI and the Rune UI.

use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::blocking::{Client as HttpClient, RequestBuilder, Response};
use serde::de::DeserializeOwned;
use serde_json::Value;

use suba_core::discovery::Discovered;
use suba_core::model::*;
use suba_core::preset::Preset;
use suba_core::recipe::Recipe;

#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    http: HttpClient,
}

impl Client {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Result<Self> {
        let http = HttpClient::builder()
            .timeout(Duration::from_secs(120))
            .user_agent(concat!("suba-client/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("build http client")?;
        Ok(Self {
            base: base.into().trim_end_matches('/').to_string(),
            token: token.into(),
            http,
        })
    }

    pub fn from_env() -> Result<Self> {
        let base = std::env::var("SUBA_URL").unwrap_or_else(|_| "http://127.0.0.1:7788".into());
        let token = match std::env::var("SUBA_TOKEN") {
            Ok(token) => token,
            Err(_) => std::fs::read_to_string(suba_core::default_data_dir().join("token"))
                .map(|t| t.trim().to_string())
                .unwrap_or_default(),
        };
        Self::new(base, token)
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn get(&self, path: &str) -> RequestBuilder {
        self.http
            .get(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }

    fn post(&self, path: &str) -> RequestBuilder {
        self.http
            .post(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }

    fn patch(&self, path: &str) -> RequestBuilder {
        self.http
            .patch(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }

    fn delete(&self, path: &str) -> RequestBuilder {
        self.http
            .delete(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }

    fn json<T: DeserializeOwned>(&self, resp: Response) -> Result<T> {
        let status = resp.status();
        if !status.is_success() {
            return Err(http_error(status, resp));
        }
        resp.json::<T>().context("decode response")
    }

    fn text(&self, resp: Response) -> Result<String> {
        let status = resp.status();
        if !status.is_success() {
            return Err(http_error(status, resp));
        }
        Ok(resp.text()?)
    }

    fn ok(&self, resp: Response) -> Result<()> {
        let status = resp.status();
        if !status.is_success() {
            return Err(http_error(status, resp));
        }
        Ok(())
    }

    pub fn health(&self) -> Result<Value> {
        self.json(self.get("/health").send()?)
    }

    pub fn stats(&self) -> Result<Stats> {
        self.json(self.get("/api/v1/stats").send()?)
    }

    pub fn feeds(&self) -> Result<Vec<Feed>> {
        self.json(self.get("/api/v1/feeds").send()?)
    }

    pub fn add_feed(&self, body: &NewFeed) -> Result<Feed> {
        self.json(self.post("/api/v1/feeds").json(body).send()?)
    }

    pub fn delete_feed(&self, id: i64) -> Result<()> {
        self.ok(self.delete(&format!("/api/v1/feeds/{id}")).send()?)
    }

    pub fn patch_feed(&self, id: i64, body: &FeedPatch) -> Result<Feed> {
        self.json(self.patch(&format!("/api/v1/feeds/{id}")).json(body).send()?)
    }

    pub fn refresh_feed(&self, id: i64) -> Result<i64> {
        let value: Value = self.json(self.post(&format!("/api/v1/feeds/{id}/refresh")).send()?)?;
        Ok(value.get("inserted").and_then(Value::as_i64).unwrap_or(0))
    }

    pub fn mark_feed_read(&self, id: i64) -> Result<i64> {
        let value: Value = self.json(self.post(&format!("/api/v1/feeds/{id}/read")).send()?)?;
        Ok(value.get("marked").and_then(Value::as_i64).unwrap_or(0))
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.json(self.get("/api/v1/folders").send()?)
    }

    pub fn create_folder(&self, name: &str) -> Result<Folder> {
        self.json(
            self.post("/api/v1/folders")
                .json(&serde_json::json!({ "name": name }))
                .send()?,
        )
    }

    pub fn delete_folder(&self, id: i64) -> Result<()> {
        self.ok(self.delete(&format!("/api/v1/folders/{id}")).send()?)
    }

    pub fn items(&self, filter: &ItemFilter) -> Result<Vec<Item>> {
        self.json(self.get(&items_path(filter)).send()?)
    }

    pub fn item(&self, id: i64) -> Result<Item> {
        self.json(self.get(&format!("/api/v1/items/{id}")).send()?)
    }

    pub fn presets(&self) -> Result<Vec<Preset>> {
        self.json(self.get("/api/v1/presets").send()?)
    }

    pub fn install_preset(&self, id: &str) -> Result<Value> {
        self.json(self.post(&format!("/api/v1/presets/{id}")).send()?)
    }

    pub fn fetch_fulltext(&self, id: i64) -> Result<Item> {
        self.json(self.post(&format!("/api/v1/items/{id}/fulltext")).send()?)
    }

    pub fn patch_item(&self, id: i64, body: &ItemPatch) -> Result<Item> {
        self.json(self.patch(&format!("/api/v1/items/{id}")).json(body).send()?)
    }

    pub fn search(&self, q: &str) -> Result<Vec<Item>> {
        self.json(
            self.get("/api/v1/search")
                .query(&[("q", q)])
                .send()?,
        )
    }

    pub fn import_opml(&self, bytes: &[u8]) -> Result<usize> {
        let value: Value = self.json(
            self.post("/api/v1/opml")
                .header(reqwest::header::CONTENT_TYPE, "text/x-opml")
                .body(bytes.to_vec())
                .send()?,
        )?;
        Ok(value.get("imported").and_then(Value::as_i64).unwrap_or(0) as usize)
    }

    pub fn export_opml(&self) -> Result<String> {
        self.text(self.get("/api/v1/opml").send()?)
    }

    pub fn recipes(&self) -> Result<Vec<Recipe>> {
        self.json(self.get("/api/v1/recipes").send()?)
    }

    pub fn market(&self, refresh: bool) -> Result<Value> {
        self.json(
            self.get("/api/v1/market")
                .query(&[("refresh", refresh)])
                .send()?,
        )
    }

    pub fn install_recipe(&self, id: &str) -> Result<Recipe> {
        self.json(self.post(&format!("/api/v1/market/install/{id}")).send()?)
    }

    pub fn remove_recipe(&self, id: &str) -> Result<()> {
        self.ok(self.delete(&format!("/api/v1/recipes/{id}")).send()?)
    }

    pub fn discover(&self, url: &str) -> Result<Vec<Discovered>> {
        self.json(self.post("/api/v1/discover").json(&serde_json::json!({ "url": url })).send()?)
    }
}

/// A readable error instead of dumping a whole HTML error page into the terminal.
fn http_error(status: reqwest::StatusCode, resp: Response) -> anyhow::Error {
    let body = resp.text().unwrap_or_default();
    let text = if body.trim_start().starts_with('<') {
        suba_core::util::html_to_text(&body)
    } else {
        body
    };
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut message: String = one_line.chars().take(240).collect();
    if one_line.chars().count() > 240 {
        message.push('…');
    }
    if message.is_empty() {
        message = "(empty response)".to_string();
    }
    anyhow::anyhow!("HTTP {status}: {message}")
}

fn items_path(filter: &ItemFilter) -> String {
    let mut query: Vec<String> = Vec::new();
    if let Some(feed_id) = filter.feed_id {
        query.push(format!("feed_id={feed_id}"));
    }
    if let Some(folder_id) = filter.folder_id {
        query.push(format!("folder_id={folder_id}"));
    }
    if filter.unread.unwrap_or(false) {
        query.push("unread=true".into());
    }
    if filter.starred.unwrap_or(false) {
        query.push("starred=true".into());
    }
    if let Some(limit) = filter.limit {
        query.push(format!("limit={limit}"));
    }
    if let Some(offset) = filter.offset {
        query.push(format!("offset={offset}"));
    }
    if let Some(q) = &filter.q {
        query.push(format!("q={}", urlencoding(q)));
    }
    if query.is_empty() {
        "/api/v1/items".into()
    } else {
        format!("/api/v1/items?{}", query.join("&"))
    }
}

fn urlencoding(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
