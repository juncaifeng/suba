use std::sync::OnceLock;

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use scraper::{Html, Selector};
use serde::Serialize;
use url::Url;

use crate::feed::{self, FetchStatus};
use crate::fulltext;
use crate::model::{Feed, Item, NewFeed, NewItem};
use crate::recipe;
use crate::util::{host_of, html_to_text};
use crate::{discovery, market, opml, preset, Event};
use crate::Core;

pub async fn refresh_feed(core: &Core, id: i64) -> Result<usize> {
    let feed = core.store.get_feed(id)?;
    let mut etag = None;
    let mut last_modified = None;
    let mut feed_title = None;
    let mut site_url = None;

    let items = if feed.kind == "recipe" {
        let fetched = async {
            let recipe_id = feed.recipe_id.clone().ok_or_else(|| {
                anyhow!("feed {} is a recipe feed but has no recipe_id", feed.id)
            })?;
            let recipe = recipe::load_one(&core.recipes_dir(), &recipe_id)?;
            let page = recipe::fetch_page(&core.http, &feed.url).await?;
            let is_json = !recipe.list.json_path.is_empty() || page.content_type.contains("json");
            if is_json {
                recipe::collect_json(&recipe, &page)
            } else {
                recipe::collect_html(&recipe, &page, &page.final_url)
            }
        }
        .await;
        match fetched {
            Ok(items) => items,
            Err(err) => {
                record_fetch_error(core, id, &err);
                return Err(err);
            }
        }
    } else if feed.kind == "article" {
        let page = match fulltext::fetch(&core.http, &feed.url).await {
            Ok(page) => page,
            Err(err) => {
                record_fetch_error(core, id, &err);
                return Err(err);
            }
        };
        let (meta_title, item) = match article_item(&feed.url, &page, &feed.title) {
            Ok(value) => value,
            Err(err) => {
                record_fetch_error(core, id, &err);
                return Err(err);
            }
        };
        feed_title = meta_title;
        vec![item]
    } else {
        let outcome = match feed::fetch(&core.http, &feed).await {
            Ok(outcome) => outcome,
            Err(err) => {
                record_fetch_error(core, id, &err);
                return Err(err);
            }
        };
        if outcome.status == Some(FetchStatus::NotModified) {
            core.store.set_fetch_ok(id, None, None)?;
            let _ = core.events.send(Event::FeedUpdated {
                feed_id: id,
                new_items: 0,
            });
            return Ok(0);
        }
        etag = outcome.etag;
        last_modified = outcome.last_modified;
        feed_title = outcome.title;
        site_url = outcome.site_url;
        outcome.items
    };

    let inserted = if items.is_empty() {
        0
    } else {
        core.store.insert_items(id, &items, feed.max_items)?
    };
    core.store
        .set_fetch_ok(id, etag.as_deref(), last_modified.as_deref())?;

    // A feed discovered from a bare URL starts out named after the host; adopt the
    // publisher's own title once we know it.
    let auto_named = feed.title == feed.url || feed.title == crate::util::host_of(&feed.url);
    if auto_named {
        if let Some(title) = feed_title.filter(|title| !title.trim().is_empty()) {
            core.store.set_feed_title(id, &title)?;
        }
    }
    if feed.site_url.is_none() {
        if let Some(site) = site_url {
            core.store.set_feed_site(id, &site)?;
        }
    }

    let _ = core.events.send(Event::FeedUpdated {
        feed_id: id,
        new_items: inserted,
    });
    Ok(inserted)
}

/// Persist the failure so the source stays marked (the sidebar "!") and the reason survives
/// the toast. The original error still wins if recording it fails.
fn record_fetch_error(core: &Core, id: i64, err: &anyhow::Error) {
    let message = format!("{err:#}");
    if core.store.set_fetch_error(id, &message).is_ok() {
        let _ = core.events.send(Event::FeedFailed {
            feed_id: id,
            error: message,
        });
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetInstall {
    pub added: usize,
    pub failed: Vec<PresetFailure>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetFailure {
    pub url: String,
    pub error: String,
}

/// Adds every source in a shipped preset. Sources are added independently so one dead site
/// does not block the rest of the bundle.
pub async fn install_preset(core: &Core, id: &str) -> Result<PresetInstall> {
    let presets = preset::load_all(&core.presets_dir())?;
    let preset = presets
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| anyhow!("preset {id} is not installed"))?
        .clone();
    let mut added = 0usize;
    let mut failed = Vec::new();
    for source in &preset.sources {
        let title = (!source.title.is_empty()).then_some(source.title.as_str());
        match add_url(core, &source.url, None, source.recipe_id.as_deref(), title).await {
            Ok(_) => added += 1,
            Err(err) => failed.push(PresetFailure {
                url: source.url.clone(),
                error: format!("{err:#}"),
            }),
        }
    }
    let _ = core.events.send(Event::FeedsChanged);
    Ok(PresetInstall { added, failed })
}

/// Fetches the original article and caches its readable body in the item.
pub async fn fetch_fulltext(core: &Core, item_id: i64) -> Result<Item> {
    let item = core.store.get_item(item_id)?;
    let link = item.link.trim();
    if !(link.starts_with("http://") || link.starts_with("https://")) {
        return Err(anyhow!("这篇文章没有可用于抓取全文的原文链接"));
    }
    let page = fulltext::fetch(&core.http, link).await?;
    let extracted = fulltext::extract(&page, link).ok_or_else(|| {
        anyhow!("未能从原文页面提取正文（可能是脚本渲染的页面）；可以先按 o 在浏览器打开")
    })?;
    core.store.set_item_content(item_id, &extracted.html)?;
    let _ = core.events.send(Event::ItemUpdated { item_id });
    core.store.get_item(item_id)
}

struct ArticleMeta {
    title: Option<String>,
    author: Option<String>,
    published: Option<DateTime<Utc>>,
}

fn collapse_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn article_meta(page: &str) -> ArticleMeta {
    let doc = Html::parse_document(page);
    let attr = |selector: &str, name: &str| -> Option<String> {
        let selector = Selector::parse(selector).ok()?;
        let value = doc.select(&selector).next()?.value().attr(name)?;
        let value = collapse_ws(value);
        (!value.is_empty()).then_some(value)
    };
    let text = |selector: &str| -> Option<String> {
        let selector = Selector::parse(selector).ok()?;
        let value = collapse_ws(&doc.select(&selector).next()?.text().collect::<Vec<_>>().join(" "));
        (!value.is_empty()).then_some(value)
    };

    let title = attr("meta[property=\"og:title\"]", "content")
        .or_else(|| text("#activity-name"))
        .or_else(|| text("h1"))
        .or_else(|| text("title"));
    let author = attr("meta[name=\"author\"]", "content").or_else(|| text("#js_name"));

    static CREATED: OnceLock<regex::Regex> = OnceLock::new();
    let published = CREATED
        .get_or_init(|| regex::Regex::new(r"createTime\s*=\s*'([^']+)'").expect("createTime regex"))
        .captures(page)
        .and_then(|caps| caps.get(1))
        .and_then(|m| NaiveDateTime::parse_from_str(m.as_str(), "%Y-%m-%d %H:%M").ok())
        // WeChat prints Beijing time; store UTC.
        .map(|local| local.and_utc() - Duration::hours(8));

    ArticleMeta {
        title,
        author,
        published,
    }
}

fn article_item(url: &str, page: &str, fallback_title: &str) -> Result<(Option<String>, NewItem)> {
    let meta = article_meta(page);
    let extracted = fulltext::extract(page, url).ok_or_else(|| {
        anyhow!(
            "未能从文章页面提取正文（收到 {} 字节，页面标题「{}」；可能需要浏览器验证）。可以先在浏览器打开",
            page.len(),
            meta.title.as_deref().unwrap_or("无")
        )
    })?;
    let title = meta
        .title
        .clone()
        .unwrap_or_else(|| fallback_title.to_string());
    let summary: String = html_to_text(&extracted.html).chars().take(240).collect();
    Ok((
        meta.title,
        NewItem {
            guid: url.to_string(),
            title,
            link: url.to_string(),
            author: meta.author.unwrap_or_default(),
            summary,
            content: extracted.html,
            published_at: meta.published,
        },
    ))
}

fn origin_of(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    Some(url.origin().ascii_serialization())
}

/// Accepts a WeChat article link with or without a scheme; account home pages are not articles.
fn wechat_article_url(input: &str) -> Option<String> {
    let raw = input.trim();
    let candidate = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let url = Url::parse(&candidate).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    (host == "mp.weixin.qq.com" && url.path().starts_with("/s")).then(|| url.to_string())
}

/// A WeChat article is a single complete document: add it as a one-item source.
pub async fn add_article(
    core: &Core,
    url: &str,
    folder: Option<&str>,
    title: Option<&str>,
) -> Result<Feed> {
    // Group imported articles so the sidebar does not fill with one source per link.
    let folder = folder.or(Some("公众号文章"));
    let page = fulltext::fetch(&core.http, url).await?;
    let host = host_of(url);
    let fallback = title
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(host);
    let (meta_title, item) = article_item(url, &page, &fallback)?;
    let final_title = title
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty())
        .or(meta_title)
        .unwrap_or_else(|| host_of(url));
    let site = origin_of(url);
    let id = core.store.ensure_feed(
        url,
        Some(&final_title),
        folder,
        None,
        None,
        site.as_deref(),
    )?;
    core.store.set_feed_kind(id, "article")?;
    let inserted = core.store.insert_items(id, &[item], 0)?;
    core.store.set_fetch_ok(id, None, None)?;
    let _ = core.events.send(Event::FeedsChanged);
    let _ = core.events.send(Event::FeedUpdated {
        feed_id: id,
        new_items: inserted,
    });
    core.store.get_feed(id)
}

pub async fn add_url(
    core: &Core,
    input: &str,
    folder: Option<&str>,
    recipe_id: Option<&str>,
    title: Option<&str>,
) -> Result<Feed> {
    // WeChat has no public feed for an account, but each article page is a complete,
    // readable document. Keep the article itself as a single-item source.
    if recipe_id.is_none() {
        if let Some(url) = wechat_article_url(input) {
            return add_article(core, &url, folder, title).await;
        }
    }
    let recipes = recipe::load_all(&core.recipes_dir())?;

    if let Some(rid) = recipe_id {
        let recipe = recipes
            .iter()
            .find(|r| r.id == rid)
            .ok_or_else(|| anyhow!("recipe {rid} is not installed"))?;
        let nf = NewFeed {
            url: input.trim().to_string(),
            title: Some(title.unwrap_or(&recipe.title).to_string()),
            folder: folder.map(str::to_string),
            recipe_id: Some(rid.to_string()),
            ..Default::default()
        };
        let feed = core.store.add_feed(&nf)?;
        refresh_feed(core, feed.id).await?;
        let _ = core.events.send(Event::FeedsChanged);
        return core.store.get_feed(feed.id);
    }

    let found = discovery::discover(&core.http, input, &recipes).await?;
    let picked = found
        .iter()
        .find(|d| d.kind == "feed")
        .or_else(|| found.first())
        .ok_or_else(|| anyhow!("nothing to subscribe to at {input}"))?;

    let nf = NewFeed {
        url: picked.url.clone(),
        title: Some(title.unwrap_or(&picked.title).to_string()),
        folder: folder.map(str::to_string),
        recipe_id: picked.recipe_id.clone(),
        ..Default::default()
    };
    let feed = core.store.add_feed(&nf)?;
    refresh_feed(core, feed.id).await?;
    let _ = core.events.send(Event::FeedsChanged);
    core.store.get_feed(feed.id)
}

pub fn import_opml(core: &Core, bytes: &[u8]) -> Result<usize> {
    let entries = opml::parse(bytes)?;
    let mut count = 0usize;
    for entry in entries {
        core.store.ensure_feed(
            &entry.xml_url,
            Some(&entry.title),
            entry.folder.as_deref(),
            None,
            None,
            entry.html_url.as_deref(),
        )?;
        count += 1;
    }
    let _ = core.events.send(Event::FeedsChanged);
    Ok(count)
}

pub fn export_opml(core: &Core) -> Result<String> {
    let feeds = core.store.list_feeds()?;
    let folders = core.store.list_folders()?;
    let entries = opml::from_db(&feeds, &folders);
    opml::build("suba subscriptions", &entries)
}

pub async fn install_recipe(core: &Core, id: &str) -> Result<recipe::Recipe> {
    let market = market::Market::new(core.http.clone(), &core.data_dir.join("market"));
    let manifest = market.fetch().await?;
    let entry = manifest
        .recipes
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| anyhow!("recipe {id} is not in the market manifest"))?
        .clone();
    market.install(&entry, &core.recipes_dir()).await?;
    let _ = core.events.send(Event::RecipesChanged);
    recipe::load_one(&core.recipes_dir(), id)
}

pub fn remove_recipe(core: &Core, id: &str) -> Result<()> {
    recipe::remove(&core.recipes_dir(), id)?;
    let _ = core.events.send(Event::RecipesChanged);
    Ok(())
}

pub async fn discover(core: &Core, url: &str) -> Result<Vec<discovery::Discovered>> {
    let recipes = recipe::load_all(&core.recipes_dir())?;
    discovery::discover(&core.http, url, &recipes).await
}

pub fn import_file(core: &Core, path: &str) -> Result<usize> {
    let bytes = std::fs::read(path).with_context(|| format!("read {path}"))?;
    import_opml(core, &bytes)
}
