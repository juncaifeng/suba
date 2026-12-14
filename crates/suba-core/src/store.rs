use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};

use crate::model::*;
use crate::util::{now, parse_dt, rfc3339};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS folders (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    sort       INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS feeds (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    title         TEXT NOT NULL,
    url           TEXT NOT NULL UNIQUE,
    site_url      TEXT,
    kind          TEXT NOT NULL DEFAULT 'feed',
    recipe_id     TEXT,
    config        TEXT NOT NULL DEFAULT '{}',
    folder_id     INTEGER REFERENCES folders(id) ON DELETE SET NULL,
    interval_min  INTEGER NOT NULL DEFAULT 30,
    max_items     INTEGER NOT NULL DEFAULT 0,
    etag          TEXT,
    last_modified TEXT,
    last_fetch    TEXT,
    last_error    TEXT,
    created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS items (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    feed_id      INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    guid         TEXT NOT NULL,
    title        TEXT NOT NULL DEFAULT '',
    link         TEXT NOT NULL DEFAULT '',
    author       TEXT NOT NULL DEFAULT '',
    summary      TEXT NOT NULL DEFAULT '',
    content      TEXT NOT NULL DEFAULT '',
    published_at TEXT,
    fetched_at   TEXT NOT NULL,
    read         INTEGER NOT NULL DEFAULT 0,
    starred      INTEGER NOT NULL DEFAULT 0,
    archived     INTEGER NOT NULL DEFAULT 0,
    UNIQUE(feed_id, guid)
);

CREATE INDEX IF NOT EXISTS idx_items_feed ON items(feed_id, id DESC);
CREATE INDEX IF NOT EXISTS idx_items_published ON items(published_at DESC);
CREATE INDEX IF NOT EXISTS idx_items_flags ON items(read, archived);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const FEED_COLS: &str = "id,title,url,site_url,kind,recipe_id,config,folder_id,interval_min,max_items,etag,last_modified,last_fetch,last_error,created_at";

pub struct Store {
    conn: Mutex<Connection>,
}

fn feed_from_row(row: &Row<'_>) -> rusqlite::Result<Feed> {
    let config: String = row.get(6)?;
    Ok(Feed {
        id: row.get(0)?,
        title: row.get(1)?,
        url: row.get(2)?,
        site_url: row.get(3)?,
        kind: row.get(4)?,
        recipe_id: row.get(5)?,
        config: serde_json::from_str(&config).unwrap_or(serde_json::Value::Null),
        folder_id: row.get(7)?,
        interval_min: row.get(8)?,
        max_items: row.get(9)?,
        etag: row.get(10)?,
        last_modified: row.get(11)?,
        last_fetch: parse_dt(row.get(12)?),
        last_error: row.get(13)?,
        unread: 0,
        created_at: parse_dt(row.get(14)?).unwrap_or_else(now),
    })
}

fn item_from_row(row: &Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        feed_id: row.get(1)?,
        feed_title: row.get(2)?,
        guid: row.get(3)?,
        title: row.get(4)?,
        link: row.get(5)?,
        author: row.get(6)?,
        summary: row.get(7)?,
        content: row.get(8)?,
        published_at: parse_dt(row.get(9)?),
        fetched_at: parse_dt(row.get(10)?).unwrap_or_else(now),
        read: row.get(11)?,
        starred: row.get(12)?,
        archived: row.get(13)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("create data dir {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().expect("store mutex poisoned")
    }

    // ---------------------------------------------------------------- folders

    pub fn list_folders(&self) -> Result<Vec<Folder>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, name, sort FROM folders ORDER BY sort, id")?;
        let rows = stmt.query_map([], |row| {
            Ok(Folder {
                id: row.get(0)?,
                name: row.get(1)?,
                sort: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_folder(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        let conn = self.conn();
        let existing: Option<i64> = conn
            .query_row("SELECT id FROM folders WHERE name = ?1", [name], |r| r.get(0))
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        conn.execute(
            "INSERT INTO folders(name, sort, created_at) VALUES (?1, ?2, ?3)",
            params![name, 0, rfc3339(now())],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_folder(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM folders WHERE id = ?1", [id])?;
        Ok(())
    }

    fn folder_id_for(&self, name: Option<&str>) -> Result<Option<i64>> {
        match name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => self.add_folder(name).map(Some),
            None => Ok(None),
        }
    }

    // ------------------------------------------------------------------ feeds

    pub fn list_feeds(&self) -> Result<Vec<Feed>> {
        let conn = self.conn();
        let sql = format!(
            "SELECT {FEED_COLS}, \
             (SELECT COUNT(*) FROM items i WHERE i.feed_id = feeds.id AND i.read = 0 AND i.archived = 0) \
             FROM feeds ORDER BY id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            let mut feed = feed_from_row(row)?;
            feed.unread = row.get(15)?;
            Ok(feed)
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_feed(&self, id: i64) -> Result<Feed> {
        let conn = self.conn();
        let sql = format!("SELECT {FEED_COLS} FROM feeds WHERE id = ?1");
        let mut feed = conn.query_row(&sql, [id], feed_from_row)?;
        feed.unread = conn.query_row(
            "SELECT COUNT(*) FROM items WHERE feed_id = ?1 AND read = 0 AND archived = 0",
            [id],
            |r| r.get(0),
        )?;
        Ok(feed)
    }

    pub fn get_feed_by_url(&self, url: &str) -> Result<Option<Feed>> {
        let conn = self.conn();
        let sql = format!("SELECT {FEED_COLS} FROM feeds WHERE url = ?1");
        let found = conn
            .query_row(&sql, [url], feed_from_row)
            .optional()?;
        Ok(found)
    }

    pub fn add_feed(&self, nf: &NewFeed) -> Result<Feed> {
        let folder_id = match nf.folder_id {
            Some(id) => Some(id),
            None => self.folder_id_for(nf.folder.as_deref())?,
        };
        let config = nf
            .config
            .clone()
            .unwrap_or_else(|| serde_json::json!({}))
            .to_string();
        let kind = if nf.recipe_id.is_some() { "recipe" } else { "feed" };
        let explicit_title = nf
            .title
            .as_deref()
            .map(str::trim)
            .is_some_and(|title| !title.is_empty());
        let title = nf.title.clone().unwrap_or_else(|| nf.url.clone());
        let conn = self.conn();
        conn.execute(
            "INSERT INTO feeds(title, url, site_url, kind, recipe_id, config, folder_id, interval_min, max_items, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(url) DO UPDATE SET
                 title = CASE WHEN ?11 THEN excluded.title ELSE feeds.title END,
                 recipe_id = COALESCE(excluded.recipe_id, feeds.recipe_id),
                 kind = excluded.kind,
                 folder_id = COALESCE(excluded.folder_id, feeds.folder_id),
                 interval_min = excluded.interval_min,
                 max_items = excluded.max_items",
            params![
                title,
                nf.url.trim(),
                Option::<String>::None,
                kind,
                nf.recipe_id,
                config,
                folder_id,
                nf.interval_min.unwrap_or(30).max(1),
                nf.max_items.unwrap_or(0).max(0),
                rfc3339(now()),
                i64::from(explicit_title),
            ],
        )?;
        drop(conn);
        self.get_feed_by_url(nf.url.trim())?
            .context("feed vanished after insert")
    }

    pub fn ensure_feed(
        &self,
        url: &str,
        title: Option<&str>,
        folder: Option<&str>,
        recipe_id: Option<&str>,
        config: Option<serde_json::Value>,
        site_url: Option<&str>,
    ) -> Result<i64> {
        let nf = NewFeed {
            url: url.to_string(),
            title: title.map(|s| s.to_string()),
            folder: folder.map(|s| s.to_string()),
            folder_id: None,
            recipe_id: recipe_id.map(|s| s.to_string()),
            interval_min: None,
            max_items: None,
            config,
        };
        let feed = self.add_feed(&nf)?;
        if let Some(site) = site_url {
            let conn = self.conn();
            conn.execute(
                "UPDATE feeds SET site_url = ?1 WHERE id = ?2 AND site_url IS NULL",
                params![site, feed.id],
            )?;
        }
        Ok(feed.id)
    }

    pub fn update_feed(&self, id: i64, patch: &FeedPatch) -> Result<()> {
        let folder_id = match &patch.folder {
            Some(name) => self.folder_id_for(name.as_deref())?,
            None => return self.update_feed_simple(id, patch),
        };
        let conn = self.conn();
        if let Some(title) = &patch.title {
            conn.execute("UPDATE feeds SET title = ?1 WHERE id = ?2", params![title, id])?;
        }
        if let Some(interval) = patch.interval_min {
            conn.execute(
                "UPDATE feeds SET interval_min = ?1 WHERE id = ?2",
                params![interval.max(1), id],
            )?;
        }
        if let Some(max) = patch.max_items {
            conn.execute(
                "UPDATE feeds SET max_items = ?1 WHERE id = ?2",
                params![max.max(0), id],
            )?;
        }
        conn.execute(
            "UPDATE feeds SET folder_id = ?1 WHERE id = ?2",
            params![folder_id, id],
        )?;
        Ok(())
    }

    fn update_feed_simple(&self, id: i64, patch: &FeedPatch) -> Result<()> {
        let conn = self.conn();
        if let Some(title) = &patch.title {
            conn.execute("UPDATE feeds SET title = ?1 WHERE id = ?2", params![title, id])?;
        }
        if let Some(interval) = patch.interval_min {
            conn.execute(
                "UPDATE feeds SET interval_min = ?1 WHERE id = ?2",
                params![interval.max(1), id],
            )?;
        }
        if let Some(max) = patch.max_items {
            conn.execute(
                "UPDATE feeds SET max_items = ?1 WHERE id = ?2",
                params![max.max(0), id],
            )?;
        }
        Ok(())
    }

    pub fn delete_feed(&self, id: i64) -> Result<()> {
        self.conn().execute("DELETE FROM feeds WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn set_feed_title(&self, id: i64, title: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET title = ?1 WHERE id = ?2",
            params![title, id],
        )?;
        Ok(())
    }

    pub fn set_feed_site(&self, id: i64, site_url: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET site_url = ?1 WHERE id = ?2 AND site_url IS NULL",
            params![site_url, id],
        )?;
        Ok(())
    }

    /// The kind a feed is collected as: `feed` (RSS/Atom/JSONFeed), `recipe` (scraped list)
    /// or `article` (one web page kept as a single-item source).
    pub fn set_feed_kind(&self, id: i64, kind: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET kind = ?1 WHERE id = ?2",
            params![kind, id],
        )?;
        Ok(())
    }

    pub fn set_fetch_ok(
        &self,
        id: i64,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET last_fetch = ?1, last_error = NULL, etag = COALESCE(?2, etag), last_modified = COALESCE(?3, last_modified) WHERE id = ?4",
            params![rfc3339(now()), etag, last_modified, id],
        )?;
        Ok(())
    }

    /// Records why the last attempt failed without touching `last_fetch`: the header and
    /// empty state keep showing the last *successful* sync, while the sidebar marks the source.
    pub fn set_fetch_error(&self, id: i64, error: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET last_error = ?1 WHERE id = ?2",
            params![error, id],
        )?;
        Ok(())
    }

    pub fn due_feeds(&self, at: DateTime<Utc>) -> Result<Vec<Feed>> {
        let feeds = self.list_feeds()?;
        Ok(feeds
            .into_iter()
            .filter(|f| match f.last_fetch {
                None => true,
                Some(last) => {
                    let elapsed = (at - last).num_minutes();
                    elapsed >= f.interval_min.max(1)
                }
            })
            .collect())
    }

    // ------------------------------------------------------------------ items

    pub fn insert_items(&self, feed_id: i64, items: &[NewItem], max_items: i64) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO items(feed_id, guid, title, link, author, summary, content, published_at, fetched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(feed_id, guid) DO NOTHING",
            )?;
            for item in items {
                let n = stmt.execute(params![
                    feed_id,
                    item.guid,
                    item.title,
                    item.link,
                    item.author,
                    item.summary,
                    item.content,
                    item.published_at.map(rfc3339),
                    rfc3339(now()),
                ])?;
                inserted += n;
            }
        }
        if max_items > 0 {
            tx.execute(
                "DELETE FROM items WHERE feed_id = ?1 AND id NOT IN (
                    SELECT id FROM items WHERE feed_id = ?1
                    ORDER BY COALESCE(published_at, fetched_at) DESC, id DESC
                    LIMIT ?2
                )",
                params![feed_id, max_items],
            )?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn list_items(&self, filter: &ItemFilter) -> Result<Vec<Item>> {
        let mut sql = String::from(
            "SELECT i.id, i.feed_id, f.title, i.guid, i.title, i.link, i.author, i.summary, i.content,
                    i.published_at, i.fetched_at, i.read, i.starred, i.archived
             FROM items i JOIN feeds f ON f.id = i.feed_id WHERE 1 = 1",
        );
        let mut args: Vec<SqlValue> = Vec::new();

        if let Some(feed_id) = filter.feed_id {
            sql.push_str(" AND i.feed_id = ?");
            args.push(feed_id.into());
        }
        if let Some(folder_id) = filter.folder_id {
            sql.push_str(" AND f.folder_id = ?");
            args.push(folder_id.into());
        }
        if filter.unread.unwrap_or(false) {
            sql.push_str(" AND i.read = 0");
        }
        if filter.starred.unwrap_or(false) {
            sql.push_str(" AND i.starred = 1");
        }
        if filter.archived.unwrap_or(false) {
            sql.push_str(" AND i.archived = 1");
        } else {
            sql.push_str(" AND i.archived = 0");
        }
        if let Some(q) = filter.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            sql.push_str(" AND (i.title LIKE ? OR i.summary LIKE ? OR i.content LIKE ?)");
            let like = format!("%{q}%");
            args.push(like.clone().into());
            args.push(like.clone().into());
            args.push(like.into());
        }
        sql.push_str(" ORDER BY COALESCE(i.published_at, i.fetched_at) DESC, i.id DESC LIMIT ? OFFSET ?");
        args.push(filter.limit.unwrap_or(50).clamp(1, 500).into());
        args.push(filter.offset.unwrap_or(0).max(0).into());

        let conn = self.conn();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), item_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_item(&self, id: i64) -> Result<Item> {
        let conn = self.conn();
        let item = conn.query_row(
            "SELECT i.id, i.feed_id, f.title, i.guid, i.title, i.link, i.author, i.summary, i.content,
                    i.published_at, i.fetched_at, i.read, i.starred, i.archived
             FROM items i JOIN feeds f ON f.id = i.feed_id WHERE i.id = ?1",
            [id],
            item_from_row,
        )?;
        Ok(item)
    }

    pub fn patch_item(&self, id: i64, patch: &ItemPatch) -> Result<()> {
        let conn = self.conn();
        if let Some(read) = patch.read {
            conn.execute("UPDATE items SET read = ?1 WHERE id = ?2", params![read, id])?;
        }
        if let Some(starred) = patch.starred {
            conn.execute("UPDATE items SET starred = ?1 WHERE id = ?2", params![starred, id])?;
        }
        if let Some(archived) = patch.archived {
            conn.execute("UPDATE items SET archived = ?1 WHERE id = ?2", params![archived, id])?;
        }
        Ok(())
    }

    /// Replaces an item body after full-text extraction; the summary and metadata stay put.
    pub fn set_item_content(&self, id: i64, content: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE items SET content = ?1 WHERE id = ?2",
            params![content, id],
        )?;
        Ok(())
    }

    pub fn mark_feed_read(&self, feed_id: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE items SET read = 1 WHERE feed_id = ?1 AND read = 0",
            [feed_id],
        )?)
    }

    pub fn stats(&self) -> Result<Stats> {
        let conn = self.conn();
        let one = |sql: &str| -> rusqlite::Result<i64> { conn.query_row(sql, [], |r| r.get(0)) };
        Ok(Stats {
            feeds: one("SELECT COUNT(*) FROM feeds")?,
            folders: one("SELECT COUNT(*) FROM folders")?,
            items: one("SELECT COUNT(*) FROM items")?,
            unread: one("SELECT COUNT(*) FROM items WHERE read = 0 AND archived = 0")?,
            starred: one("SELECT COUNT(*) FROM items WHERE starred = 1 AND archived = 0")?,
        })
    }

    pub fn unread_count(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT COUNT(*) FROM items WHERE read = 0 AND archived = 0", [], |r| r.get(0))?)
    }

    // --------------------------------------------------------------- settings

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn();
        Ok(conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
