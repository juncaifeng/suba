use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    pub sort: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub id: i64,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub site_url: Option<String>,
    /// "feed" for RSS/Atom/JSONFeed, "recipe" for a scraped page.
    pub kind: String,
    #[serde(default)]
    pub recipe_id: Option<String>,
    pub config: serde_json::Value,
    #[serde(default)]
    pub folder_id: Option<i64>,
    pub interval_min: i64,
    pub max_items: i64,
    #[serde(default)]
    pub last_fetch: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub unread: i64,
    pub created_at: DateTime<Utc>,
    #[serde(skip)]
    pub etag: Option<String>,
    #[serde(skip)]
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewFeed {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub folder_id: Option<i64>,
    #[serde(default)]
    pub recipe_id: Option<String>,
    #[serde(default)]
    pub interval_min: Option<i64>,
    #[serde(default)]
    pub max_items: Option<i64>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: i64,
    pub feed_id: i64,
    #[serde(default)]
    pub feed_title: String,
    pub guid: String,
    pub title: String,
    pub link: String,
    pub author: String,
    pub summary: String,
    pub content: String,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    pub fetched_at: DateTime<Utc>,
    pub read: bool,
    pub starred: bool,
    pub archived: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemFilter {
    #[serde(default)]
    pub feed_id: Option<i64>,
    #[serde(default)]
    pub folder_id: Option<i64>,
    #[serde(default)]
    pub unread: Option<bool>,
    #[serde(default)]
    pub starred: Option<bool>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemPatch {
    #[serde(default)]
    pub read: Option<bool>,
    #[serde(default)]
    pub starred: Option<bool>,
    #[serde(default)]
    pub archived: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub interval_min: Option<i64>,
    #[serde(default)]
    pub max_items: Option<i64>,
    /// When present, move the feed into the named folder ("" or null = inbox).
    #[serde(default)]
    pub folder: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewItem {
    pub guid: String,
    pub title: String,
    pub link: String,
    pub author: String,
    pub summary: String,
    pub content: String,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub feeds: i64,
    pub folders: i64,
    pub items: i64,
    pub unread: i64,
    pub starred: i64,
}
