use anyhow::{bail, Context, Result};
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use reqwest::StatusCode;

use crate::model::{Feed, NewItem};
use crate::util::{absolutize, html_to_text};

const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchStatus {
    Modified,
    NotModified,
}

#[derive(Debug, Default)]
pub struct FetchOutcome {
    pub status: Option<FetchStatus>,
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub items: Vec<NewItem>,
}

impl FetchOutcome {
    pub fn not_modified() -> Self {
        Self {
            status: Some(FetchStatus::NotModified),
            ..Default::default()
        }
    }
}

pub async fn fetch(client: &reqwest::Client, feed: &Feed) -> Result<FetchOutcome> {
    let mut req = client.get(&feed.url);
    if let Some(etag) = feed.etag.as_deref() {
        req = req.header(IF_NONE_MATCH, etag);
    }
    if let Some(lm) = feed.last_modified.as_deref() {
        req = req.header(IF_MODIFIED_SINCE, lm);
    }
    let resp = req.send().await.with_context(|| format!("GET {}", feed.url))?;

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(FetchOutcome::not_modified());
    }
    let resp = resp.error_for_status().with_context(|| format!("GET {}", feed.url))?;

    let etag = header_string(&resp, ETAG.as_str());
    let last_modified = header_string(&resp, LAST_MODIFIED.as_str());
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_BODY {
        bail!("response too large ({} bytes)", bytes.len());
    }

    let parsed = feed_rs::parser::parse(bytes.as_ref()).context("parse feed document")?;
    let base = feed.site_url.clone().unwrap_or_else(|| feed.url.clone());
    let mut items = Vec::with_capacity(parsed.entries.len());

    for entry in parsed.entries {
        let link = entry
            .links
            .iter()
            .find(|l| l.rel.as_deref().unwrap_or("alternate") == "alternate")
            .or_else(|| entry.links.first())
            .map(|l| absolutize(&base, &l.href))
            .unwrap_or_default();

        let mut guid = entry.id.trim().to_string();
        if guid.is_empty() {
            guid = link.clone();
        }
        if guid.is_empty() {
            continue;
        }

        let summary_html = entry
            .summary
            .as_ref()
            .map(|t| t.content.clone())
            .unwrap_or_default();
        let content_html = entry
            .content
            .as_ref()
            .and_then(|c| c.body.clone())
            .filter(|body| !body.trim().is_empty())
            .unwrap_or_else(|| summary_html.clone());

        items.push(NewItem {
            guid,
            title: entry
                .title
                .as_ref()
                .map(|t| t.content.trim().to_string())
                .unwrap_or_default(),
            link,
            author: entry
                .authors
                .first()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            summary: html_to_text(&summary_html),
            content: content_html,
            published_at: entry.published.or(entry.updated),
        });
    }

    Ok(FetchOutcome {
        status: Some(FetchStatus::Modified),
        title: parsed
            .title
            .map(|t| t.content.trim().to_string())
            .filter(|t| !t.is_empty()),
        site_url: parsed
            .links
            .iter()
            .find(|l| l.rel.as_deref() == Some("alternate"))
            .or_else(|| parsed.links.first())
            .map(|l| l.href.clone()),
        etag,
        last_modified,
        items,
    })
}

fn header_string(resp: &reqwest::Response, name: &str) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}
