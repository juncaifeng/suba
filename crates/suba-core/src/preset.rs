//! Public preset subscriptions shipped with the app (the local "market").
//!
//! A preset is a named bundle of sources. Users add only the bundles (or, from the UI, the
//! sources) they want; nothing is subscribed automatically.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sources: Vec<PresetSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PresetSource {
    #[serde(default)]
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub recipe_id: Option<String>,
}

pub fn load_all(dir: &Path) -> Result<Vec<Preset>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(err) => return Err(err).context("read presets dir"),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "skip unreadable preset");
                continue;
            }
        };
        match serde_json::from_str::<Preset>(&text) {
            Ok(preset) if !preset.id.is_empty() => out.push(preset),
            Ok(_) => tracing::warn!(path = %path.display(), "preset has no id"),
            Err(err) => tracing::warn!(path = %path.display(), error = %err, "skip invalid preset"),
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_sorts_presets_skipping_bad_files() {
        let dir = std::env::temp_dir().join(format!("suba-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("b.json"),
            r#"{"id":"b","title":"B","sources":[{"url":"https://example.com/b"}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("a.json"),
            r#"{"id":"a","title":"A","sources":[]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("broken.json"), "not json").unwrap();

        let presets = load_all(&dir).unwrap();
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].id, "a");
        assert_eq!(presets[1].sources[0].url, "https://example.com/b");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
