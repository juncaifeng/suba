//! Given a site URL, find something subscribable: a feed, or a matching recipe.

use anyhow::{anyhow, Result};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};

use crate::recipe::{self, Recipe};
use crate::util::{host_of, absolutize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Discovered {
    pub url: String,
    pub title: String,
    pub kind: String,
    pub site_url: Option<String>,
    pub recipe_id: Option<String>,
}

const COMMON_PATHS: &[&str] = &[
    "/feed",
    "/rss",
    "/rss.xml",
    "/atom.xml",
    "/index.xml",
    "/feed.xml",
    "/feeds/all.atom.xml",
    "/?feed=rss2",
];

pub async fn discover(
    client: &reqwest::Client,
    input: &str,
    recipes: &[Recipe],
) -> Result<Vec<Discovered>> {
    let input = normalize(input);
    let host = host_of(&input);
    let mut found: Vec<Discovered> = Vec::new();

    let direct = probe(client, &input).await;
    if let Some(kind) = direct {
        found.push(Discovered {
            url: input.clone(),
            title: host.clone(),
            kind: kind.to_string(),
            site_url: Some(input.clone()),
            recipe_id: None,
        });
        return Ok(dedup(found));
    }

    let body = match client.get(&input).send().await {
        Ok(resp) => resp.text().await.unwrap_or_default(),
        Err(_) => String::new(),
    };
    // scraper::Html is not Send (tendril), so never hold it across an await.
    let links: Vec<(String, String)> = {
        let doc = Html::parse_document(&body);
        let link_sel = Selector::parse("link[rel~=\"alternate\"]").expect("static selector");
        let mut links = Vec::new();
        for el in doc.select(&link_sel) {
            let kind_attr = el.value().attr("type").unwrap_or("").to_ascii_lowercase();
            if !(kind_attr.contains("rss")
                || kind_attr.contains("atom")
                || kind_attr.contains("json"))
            {
                continue;
            }
            if let Some(href) = el.value().attr("href") {
                links.push((
                    absolutize(&input, href),
                    el.value().attr("title").unwrap_or("").to_string(),
                ));
            }
        }
        links
    };

    for (url, title) in links {
        if let Some(kind) = probe(client, &url).await {
            found.push(Discovered {
                url,
                title: if title.is_empty() {
                    host.clone()
                } else {
                    title
                },
                kind: kind.to_string(),
                site_url: Some(input.clone()),
                recipe_id: None,
            });
        }
    }

    if found.is_empty() {
        if let Ok(base) = url::Url::parse(&input) {
            for path in COMMON_PATHS {
                let candidate = base.join(path).map(|u| u.to_string()).unwrap_or_default();
                if candidate == input {
                    continue;
                }
                if let Some(kind) = probe(client, &candidate).await {
                    found.push(Discovered {
                        url: candidate,
                        title: host.clone(),
                        kind: kind.to_string(),
                        site_url: Some(input.clone()),
                        recipe_id: None,
                    });
                    break;
                }
            }
        }
    }

    if let Some(recipe) = recipes.iter().find(|r| r.matches_host(&host)) {
        found.push(Discovered {
            url: input.clone(),
            title: if recipe.title.is_empty() {
                host.clone()
            } else {
                recipe.title.clone()
            },
            kind: "recipe".into(),
            site_url: Some(input.clone()),
            recipe_id: Some(recipe.id.clone()),
        });
    }

    let found = dedup(found);
    if found.is_empty() {
        return Err(anyhow!(
            "没有在 {input} 找到可订阅的 Feed；可以安装一个 recipe 后重试"
        ));
    }
    Ok(found)
}

fn normalize(input: &str) -> String {
    let input = input.trim();
    if input.starts_with("http://") || input.starts_with("https://") {
        input.to_string()
    } else {
        format!("https://{input}")
    }
}

async fn probe(client: &reqwest::Client, url: &str) -> Option<&'static str> {
    let resp = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
    let head = head.trim_start();
    if content_type.contains("json") || head.starts_with('{') {
        // Only a JSONFeed is a feed. JSON APIs (GitHub search, product endpoints) often
        // return an `items` array too; treating those as feeds hides a matching recipe and
        // ends in "parse feed document".
        let jsonfeed = head.contains("jsonfeed.org")
            || (head.contains("\"version\"")
                && head.contains("\"items\"")
                && (head.contains("\"title\"")
                    || head.contains("\"home_page_url\"")
                    || head.contains("\"feed_url\"")));
        if jsonfeed {
            return Some("feed");
        }
    }
    if head.starts_with("<?xml") || head.starts_with("<rss") || head.starts_with("<feed") {
        return Some("feed");
    }
    None
}

fn dedup(found: Vec<Discovered>) -> Vec<Discovered> {
    let mut out: Vec<Discovered> = Vec::new();
    for item in found {
        if !out.iter().any(|seen| seen.url == item.url && seen.recipe_id == item.recipe_id) {
            out.push(item);
        }
    }
    out
}

pub fn recipes_for(recipes: &[Recipe], host: &str) -> Vec<Recipe> {
    recipes
        .iter()
        .filter(|r| r.matches_host(host))
        .cloned()
        .collect()
}

pub fn recipe_catalog(recipes: &[Recipe]) -> Vec<recipe::Recipe> {
    recipes.to_vec()
}
