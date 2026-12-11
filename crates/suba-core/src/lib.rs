//! suba-core: the kernel. Feed collection, storage, OPML, recipes and market.
//!
//! Nothing in this crate knows about HTTP routing, the CLI or the Rune UI.

pub mod discovery;
pub mod events;
pub mod feed;
pub mod market;
pub mod model;
pub mod opml;
pub mod ops;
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
