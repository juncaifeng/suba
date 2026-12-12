//! suba-core: the kernel. Feed collection, storage, OPML, recipes and market.
//!
//! Nothing in this crate knows about HTTP routing, the CLI or the Rune UI.

pub mod discovery;
pub mod events;
pub mod feed;
pub mod fulltext;
pub mod market;
pub mod model;
pub mod opml;
pub mod ops;
pub mod preset;
pub mod recipe;
pub mod scheduler;
pub mod store;
pub mod util;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::broadcast;

pub use events::Event;
pub use model::*;

use crate::store::Store;

pub struct Core {
    pub data_dir: PathBuf,
    pub store: Arc<Store>,
    pub http: reqwest::Client,
    pub events: broadcast::Sender<Event>,
}

impl Core {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        util::ensure_dir(&data_dir)?;
        util::ensure_dir(&data_dir.join("recipes"))?;
        util::ensure_dir(&data_dir.join("presets"))?;
        // The Windows package ships `recipes/` and `presets/` next to the exe. Seed them into
        // the data directory so a fresh install can use them offline, without overwriting ones
        // the user installed or edited.
        seed_bundled_recipes(&data_dir);
        seed_bundled_presets(&data_dir);
        let store = Arc::new(Store::open(&data_dir.join("suba.db"))?);
        let http = reqwest::Client::builder()
            .user_agent(concat!("suba/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .context("build http client")?;
        let (events, _) = broadcast::channel(256);
        Ok(Arc::new(Self {
            data_dir,
            store,
            http,
            events,
        }))
    }

    pub fn recipes_dir(&self) -> PathBuf {
        self.data_dir.join("recipes")
    }

    pub fn presets_dir(&self) -> PathBuf {
        self.data_dir.join("presets")
    }
}

fn seed_bundled_recipes(data_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = exe.parent() {
        seed_recipes_from(&dir.join("recipes"), &data_dir.join("recipes"));
    }
}

fn seed_bundled_presets(data_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = exe.parent() {
        seed_presets_from(&dir.join("presets"), &data_dir.join("presets"));
    }
}

fn seed_presets_from(bundled: &Path, target: &Path) {
    let Ok(entries) = std::fs::read_dir(bundled) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let dest = target.join(name);
        if dest.exists() {
            continue;
        }
        let _ = std::fs::copy(&path, &dest);
    }
}

fn seed_recipes_from(bundled: &Path, target: &Path) {
    let Ok(entries) = std::fs::read_dir(bundled) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) == Some("manifest.json") {
            continue;
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let dest = target.join(name);
        if dest.exists() {
            continue;
        }
        let _ = std::fs::copy(&path, &dest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_bundled_recipes_without_overwriting() {
        let root = std::env::temp_dir().join(format!("suba-seed-recipes-{}", std::process::id()));
        let bundled = root.join("bundled");
        let target = root.join("data/recipes");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::create_dir_all(&target).unwrap();

        std::fs::write(bundled.join("hacker-news.json"), "{\"id\":\"hacker-news\"}").unwrap();
        std::fs::write(bundled.join("manifest.json"), "{}").unwrap();
        std::fs::write(target.join("hacker-news.json"), "{\"id\":\"custom\"}").unwrap();

        seed_recipes_from(&bundled, &target);

        assert_eq!(
            std::fs::read_to_string(target.join("hacker-news.json")).unwrap(),
            "{\"id\":\"custom\"}",
            "an installed recipe must not be overwritten"
        );
        assert!(
            !target.join("manifest.json").exists(),
            "the market manifest is not a recipe"
        );
        assert!(
            std::fs::read_dir(&target).unwrap().count() == 1,
            "only the non-existing recipe is copied"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copies_a_missing_bundled_recipe() {
        let root = std::env::temp_dir().join(format!("suba-seed-new-{}", std::process::id()));
        let bundled = root.join("bundled");
        let target = root.join("data/recipes");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(bundled.join("v2ex.json"), "{\"id\":\"v2ex\"}").unwrap();

        seed_recipes_from(&bundled, &target);

        assert_eq!(
            std::fs::read_to_string(target.join("v2ex.json")).unwrap(),
            "{\"id\":\"v2ex\"}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// ~/.suba (or %USERPROFILE%\.suba); SUBA_DATA overrides it.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SUBA_DATA") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".suba")
}
