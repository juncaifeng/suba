//! Declarative scraping recipes. A recipe is data, never code: CSS selectors or a
//! tiny JSON dot-path, with no scripting runtime. This is what the market installs.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};

use crate::model::NewItem;
use crate::util::{absolutize, html_to_text, json_path, json_scalar, sha256_hex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_version")]
    pub version: u32,
    /// Host globs this recipe knows how to scrape, e.g. "news.ycombinator.com" or "*.example.com".
    #[serde(default, rename = "match")]
    pub matches: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub homepage: String,
    pub list: ListSpec,
    #[serde(default)]
    pub fields: BTreeMap<String, FieldSpec>,
    /// Optional alternate URL template, e.g. "https://example.com/page/{page}".
    #[serde(default)]
    pub page_url: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListSpec {
    #[serde(default)]
    pub selector: String,
    #[serde(default)]
    pub json_path: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FieldSpec {
    #[serde(default)]
    pub selector: String,
    #[serde(default)]
    pub attr: Option<String>,
    #[serde(default)]
    pub json: String,
    #[serde(default)]
    pub abs: bool,
    #[serde(default)]
    pub regex: Option<String>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub date_format: Option<String>,
}

fn default_version() -> u32 {
    1
}

fn default_limit() -> usize {
    50
}

impl Recipe {
    pub fn matches_host(&self, host: &str) -> bool {
        self.matches.iter().any(|pattern| glob_match(pattern, host))
    }
}

fn glob_match(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim().to_ascii_lowercase();
    let host = host.trim().to_ascii_lowercase();
    if let Some(suffix) = pattern.strip_prefix("*.") {
        host == suffix || host.ends_with(&format!(".{suffix}"))
    } else {
        host == pattern
    }
}

pub fn load_all(dir: &Path) -> Result<Vec<Recipe>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e).context("read recipes dir"),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        match serde_json::from_str::<Recipe>(&text) {
            Ok(recipe) => out.push(recipe),
            Err(e) => tracing::warn!(path = %path.display(), error = %e, "skip invalid recipe"),
        }
    }
    out.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
    Ok(out)
}

pub fn load_one(dir: &Path, id: &str) -> Result<Recipe> {
    let path = dir.join(format!("{}.json", safe_id(id)?));
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("read recipe {}", path.display()))?;
    Ok(serde_json::from_str(&text)?)
}

pub fn save(dir: &Path, id: &str, bytes: &[u8]) -> Result<Recipe> {
    let recipe: Recipe = serde_json::from_slice(bytes).context("recipe is not valid JSON")?;
    if recipe.id != id {
        return Err(anyhow!(
            "recipe id mismatch: manifest says {} but file says {}",
            id,
            recipe.id
        ));
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(format!("{}.json", safe_id(id)?)), bytes)?;
    Ok(recipe)
}

pub fn remove(dir: &Path, id: &str) -> Result<()> {
    let path = dir.join(format!("{}.json", safe_id(id)?));
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn safe_id(id: &str) -> Result<&str> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(anyhow!("invalid recipe id {id:?}"));
    }
    Ok(id)
}

pub struct Fetched {
    pub body: String,
    pub content_type: String,
    pub final_url: String,
}

pub async fn fetch_page(client: &reqwest::Client, url: &str) -> Result<Fetched> {
    let resp = client
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8")
        .send()
        .await
        .with_context(|| format!("GET {url}"))?
        .error_for_status()?;
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let final_url = resp.url().to_string();
    let bytes = resp.bytes().await?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(anyhow!("page too large ({} bytes)", bytes.len()));
    }
    Ok(Fetched {
        body: String::from_utf8_lossy(&bytes).to_string(),
        content_type,
        final_url,
    })
}

pub fn collect_html(recipe: &Recipe, page: &Fetched, base_hint: &str) -> Result<Vec<NewItem>> {
    let doc = Html::parse_document(&page.body);
    let list_sel = Selector::parse(&recipe.list.selector)
        .map_err(|e| anyhow!("bad list selector {:?}: {e}", recipe.list.selector))?;
    let base = if base_hint.is_empty() {
        page.final_url.clone()
    } else {
        base_hint.to_string()
    };
    let limit = recipe
        .list
        .limit
        .unwrap_or(recipe.limit)
        .clamp(1, 500);

    let mut items = Vec::new();
    for node in doc.select(&list_sel).take(limit) {
        let mut item = NewItem {
            guid: String::new(),
            title: String::new(),
            link: String::new(),
            author: String::new(),
            summary: String::new(),
            content: String::new(),
            published_at: None,
        };
        let mut raw_text = String::new();

        for (name, spec) in &recipe.fields {
            let value = extract_html_field(&node, spec, &base);
            match name.as_str() {
                "guid" | "id" => item.guid = value,
                "title" => item.title = value,
                "link" | "url" => item.link = value,
                "author" => item.author = value,
                "summary" => item.summary = value,
                "content" => {
                    raw_text = value;
                    item.content = html_to_text(&value);
                }
                "published" | "date" | "published_at" => {
                    item.published_at = parse_date(&value, spec.date_format.as_deref())
                }
                _ => {}
            }
        }

        if item.content.is_empty() {
            item.content = raw_text;
        }
        if item.summary.is_empty() {
            item.summary = truncate_chars(&item.content, 400);
        }
        if item.title.is_empty() {
            item.title = truncate_chars(&item.content, 80);
        }
        if item.link.is_empty() {
            item.link = base.clone();
        }
        if item.guid.is_empty() {
            item.guid = item.link.clone();
        }
        if item.guid.is_empty() {
            item.guid = sha256_hex(format!("{}|{}", item.title, item.content).as_bytes());
        }
        if !item.title.is_empty() || !item.content.is_empty() {
            items.push(item);
        }
    }
    Ok(items)
}

fn extract_html_field(node: &scraper::ElementRef<'_>, spec: &FieldSpec, base: &str) -> String {
    let element = if spec.selector.is_empty() || spec.selector == "." {
        Some(*node)
    } else {
        Selector::parse(&spec.selector)
            .ok()
            .and_then(|sel| node.select(&sel).next())
    };
    let mut value = match element {
        Some(el) => match spec.attr.as_deref() {
            None | Some("text") => el.text().collect::<Vec<_>>().join(" "),
            Some(attr) => el.value().attr(attr).unwrap_or_default().to_string(),
        },
        None => String::new(),
    };

    if let Some(template) = &spec.template {
        value = template
            .replace("{{value}}", &value)
            .replace("{{base}}", base);
    }
    value = collapse_ws(&value);
    if spec.abs {
        value = absolutize(base, &value);
    }
    if let Some(pattern) = &spec.regex {
        if let Ok(re) = regex::Regex::new(pattern) {
            if let Some(cap) = re.captures(&value) {
                value = cap
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_else(|| cap.get(0).map(|m| m.as_str().to_string()).unwrap_or_default());
            }
        }
    }
    value
}

pub fn collect_json(recipe: &Recipe, page: &Fetched) -> Result<Vec<NewItem>> {
    let root: serde_json::Value =
        serde_json::from_str(&page.body).context("response is not JSON")?;
    let list = json_path(&root, &recipe.list.json_path)
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("json_path {:?} did not find an array", recipe.list.json_path))?;
    let limit = recipe.list.limit.unwrap_or(recipe.limit).clamp(1, 500);

    let mut items = Vec::new();
    for node in list.iter().take(limit) {
        let mut item = NewItem {
            guid: String::new(),
            title: String::new(),
            link: String::new(),
            author: String::new(),
            summary: String::new(),
            content: String::new(),
            published_at: None,
        };
        for (name, spec) in &recipe.fields {
            let path = if spec.json.is_empty() {
                &spec.selector
            } else {
                &spec.json
            };
            let value = json_path(node, path).map(json_scalar).unwrap_or_default();
            match name.as_str() {
                "guid" | "id" => item.guid = value,
                "title" => item.title = value,
                "link" | "url" => item.link = value,
                "author" => item.author = value,
                "summary" => item.summary = value,
                "content" => item.content = value,
                "published" | "date" | "published_at" => {
                    item.published_at = parse_date(&value, spec.date_format.as_deref())
                }
                _ => {}
            }
        }
        if item.guid.is_empty() {
            item.guid = if item.link.is_empty() {
                sha256_hex(format!("{}|{}", item.title, item.content).as_bytes())
            } else {
                item.link.clone()
            };
        }
        if item.summary.is_empty() {
            item.summary = truncate_chars(&item.content, 400);
        }
        items.push(item);
    }
    Ok(items)
}

pub fn parse_date(raw: &str, format: Option<&str>) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(raw) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Some(fmt) = format {
        if let Ok(dt) = DateTime::parse_from_str(raw, fmt) {
            return Some(dt.with_timezone(&Utc));
        }
        if let Ok(dt) = NaiveDateTime::parse_from_str(raw, fmt) {
            return Some(dt.and_utc());
        }
        if let Ok(d) = NaiveDate::parse_from_str(raw, fmt) {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(raw, fmt) {
            return Some(dt.and_utc());
        }
        if let Ok(d) = NaiveDate::parse_from_str(raw, fmt) {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
        }
    }
    None
}

fn collapse_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    value.chars().take(max).collect::<String>() + "…"
}
