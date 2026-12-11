use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use url::Url;

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

pub fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339()
}

pub fn parse_dt(raw: Option<String>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| {
        DateTime::parse_from_rfc3339(&s)
            .ok()
            .map(|d| d.with_timezone(&Utc))
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Turn an HTML fragment into readable plain text (paragraph breaks kept).
pub fn html_to_text(html: &str) -> String {
    let fragment = scraper::Html::parse_fragment(html);
    let mut out = String::new();
    for node in fragment.tree.root().descendants() {
        if let Some(el) = scraper::ElementRef::wrap(node) {
            let name = el.value().name();
            if matches!(name, "p" | "div" | "br" | "li" | "h1" | "h2" | "h3" | "h4" | "tr") {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
        if let Some(text) = node.value().as_text() {
            out.push_str(text);
        }
    }
    let mut cleaned = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        let line = line.trim();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        cleaned.push_str(line);
        cleaned.push('\n');
    }
    cleaned.trim().to_string()
}

pub fn absolutize(base: &str, href: &str) -> String {
    if href.is_empty() {
        return String::new();
    }
    match Url::parse(href) {
        Ok(u) => u.to_string(),
        Err(_) => match Url::parse(base) {
            Ok(b) => b.join(href).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string()),
            Err(_) => href.to_string(),
        },
    }
}

pub fn host_of(raw: &str) -> String {
    Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default()
}

/// Very small dot-path lookup used by JSON recipes: "data.items[0].title".
pub fn json_path<'a>(value: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    if path.is_empty() || path == "." {
        return Some(value);
    }
    let mut cur = value;
    for raw in path.split('.') {
        let mut name = raw;
        while let Some(open) = name.find('[') {
            let head = &name[..open];
            if !head.is_empty() {
                cur = cur.get(head)?;
            }
            let close = name[open..].find(']')? + open;
            let idx: usize = name[open + 1..close].parse().ok()?;
            cur = cur.get(idx)?;
            name = &name[close + 1..];
            if name.is_empty() {
                break;
            }
        }
        if !name.is_empty() {
            cur = cur.get(name)?;
        }
    }
    Some(cur)
}

pub fn json_scalar(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn ensure_dir(path: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .map_err(|e| anyhow!("create dir {}: {e}", path.display()))
}

pub fn slug(input: &str) -> String {
    let slug: String = input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "feed".into()
    } else {
        slug
    }
}
