//! Recipe market: a JSON manifest of installable scraping recipes.
//!
//! A recipe is data (CSS selectors / JSON paths). Installing one only writes a
//! JSON file; there is no code execution anywhere in the pipeline.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::util::sha256_hex;

pub const DEFAULT_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/juncaifeng/suba/main/recipes/manifest.json";

pub fn manifest_url() -> String {
    std::env::var("SUBA_MARKET_URL").unwrap_or_else(|_| DEFAULT_MANIFEST_URL.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub recipes: Vec<Entry>,
}

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_version")]
    pub version: u32,
    /// Absolute URL or a path relative to the manifest URL.
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default, rename = "match")]
    pub matches: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub author: String,
}

pub struct Market {
    pub http: reqwest::Client,
    pub cache: PathBuf,
    pub manifest_url: String,
}

impl Market {
    pub fn new(http: reqwest::Client, cache_dir: &Path) -> Self {
        Self {
            http,
            cache: cache_dir.join("manifest.json"),
            manifest_url: manifest_url(),
        }
    }

    pub fn cached(&self) -> Option<Manifest> {
        let text = std::fs::read_to_string(&self.cache).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub async fn fetch(&self) -> Result<Manifest> {
        let resp = self
            .http
            .get(&self.manifest_url)
            .send()
            .await
            .with_context(|| format!("GET {}", self.manifest_url))?
            .error_for_status()?;
        let bytes = resp.bytes().await?;
        let manifest: Manifest = serde_json::from_slice(&bytes).context("invalid market manifest")?;
        if let Some(dir) = self.cache.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.cache, &bytes);
        Ok(manifest)
    }

    pub async fn install(&self, entry: &Entry, recipes_dir: &Path) -> Result<()> {
        let url = resolve(&self.manifest_url, &entry.url)?;
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .with_context(|| format!("GET {url}"))?
            .error_for_status()?;
        let bytes = resp.bytes().await?;
        if !entry.sha256.is_empty() {
            let actual = sha256_hex(&bytes);
            if !actual.eq_ignore_ascii_case(entry.sha256.trim()) {
                return Err(anyhow!(
                    "sha256 mismatch for {}: expected {}, got {}",
                    entry.id,
                    entry.sha256,
                    actual
                ));
            }
        }
        crate::recipe::save(recipes_dir, &entry.id, &bytes)?;
        Ok(())
    }
}

fn resolve(base: &str, relative: &str) -> Result<String> {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return Ok(relative.to_string());
    }
    let base = url::Url::parse(base)?;
    Ok(base.join(relative)?.to_string())
}
