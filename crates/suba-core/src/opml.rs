//! OPML 2.0 import/export. Nested outlines become folders.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpmlEntry {
    pub title: String,
    pub xml_url: String,
    pub html_url: Option<String>,
    pub folder: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename = "opml")]
struct Document {
    #[serde(default)]
    head: Head,
    body: Body,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Head {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Body {
    #[serde(default, rename = "outline")]
    outlines: Vec<Outline>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Outline {
    #[serde(default, rename = "@text", skip_serializing_if = "String::is_empty")]
    text: String,
    #[serde(default, rename = "@title", skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(default, rename = "@type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, rename = "@xmlUrl", skip_serializing_if = "Option::is_none")]
    xml_url: Option<String>,
    #[serde(default, rename = "@htmlUrl", skip_serializing_if = "Option::is_none")]
    html_url: Option<String>,
    #[serde(default, rename = "outline")]
    children: Vec<Outline>,
}

impl Outline {
    fn label(&self) -> String {
        let text = self.text.trim();
        if !text.is_empty() {
            return text.to_string();
        }
        self.title.trim().to_string()
    }

    fn feed(title: &str, xml_url: &str, html_url: Option<&str>) -> Self {
        Self {
            text: title.to_string(),
            title: title.to_string(),
            kind: Some("rss".into()),
            xml_url: Some(xml_url.to_string()),
            html_url: html_url.map(str::to_string),
            children: Vec::new(),
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<Vec<OpmlEntry>> {
    let text = String::from_utf8_lossy(bytes);
    let doc: Document = quick_xml::de::from_str(&text)
        .context("OPML 解析失败：不是有效的 OPML/XML")?;
    let mut out = Vec::new();
    fn walk(nodes: &[Outline], folder: Option<&str>, out: &mut Vec<OpmlEntry>) {
        for node in nodes {
            if let Some(url) = node.xml_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                let mut title = node.label();
                if title.is_empty() {
                    title = url.to_string();
                }
                out.push(OpmlEntry {
                    title,
                    xml_url: url.to_string(),
                    html_url: node.html_url.clone(),
                    folder: folder.map(str::to_string),
                });
            } else if !node.children.is_empty() {
                let label = node.label();
                walk(&node.children, Some(&label), out);
            }
        }
    }
    walk(&doc.body.outlines, None, &mut out);
    if out.is_empty() {
        return Err(anyhow!("OPML 里没有找到订阅源（带 xmlUrl 的 outline）"));
    }
    Ok(out)
}

pub fn build(title: &str, entries: &[OpmlEntry]) -> Result<String> {
    let mut doc = Document {
        head: Head {
            title: title.to_string(),
        },
        body: Body::default(),
    };

    let mut grouped: std::collections::BTreeMap<&str, Vec<&OpmlEntry>> = Default::default();
    for entry in entries {
        match entry.folder.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(folder) => grouped.entry(folder).or_default().push(entry),
            None => doc.body.outlines.push(Outline::feed(
                &entry.title,
                &entry.xml_url,
                entry.html_url.as_deref(),
            )),
        }
    }
    for (folder, items) in grouped {
        let mut group = Outline {
            text: folder.to_string(),
            title: folder.to_string(),
            ..Default::default()
        };
        for entry in items {
            group.children.push(Outline::feed(
                &entry.title,
                &entry.xml_url,
                entry.html_url.as_deref(),
            ));
        }
        doc.body.outlines.push(group);
    }

    let body = quick_xml::se::to_string(&doc).context("生成 OPML 失败")?;
    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{body}\n"))
}

pub fn from_db(feeds: &[crate::model::Feed], folders: &[crate::model::Folder]) -> Vec<OpmlEntry> {
    let names: std::collections::HashMap<i64, &str> =
        folders.iter().map(|f| (f.id, f.name.as_str())).collect();
    feeds
        .iter()
        .map(|feed| OpmlEntry {
            title: feed.title.clone(),
            xml_url: feed.url.clone(),
            html_url: feed.site_url.clone(),
            folder: feed
                .folder_id
                .and_then(|id| names.get(&id).map(|name| name.to_string())),
        })
        .collect()
}
