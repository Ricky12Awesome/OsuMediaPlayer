mod legacy;
use crate::{model::Song, visualizer};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const SORTS: &[(&str, &str)] = &[
    ("title", "Title"),
    ("artist", "Artist"),
    ("added", "Last updated"),
    ("dateAdded", "Date added"),
    ("dateSubmitted", "Date submitted"),
    ("dateRanked", "Date ranked"),
    ("lastPlayed", "Last played"),
    ("duration", "Length"),
    ("bpm", "BPM"),
    ("stars", "Difficulty"),
    ("collection", "Collection"),
    ("tags", "Tags"),
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub path: Option<PathBuf>,
    pub last: Option<String>,
    pub favorites: HashSet<String>,
    pub sort: String,
    pub descending: bool,
    pub title_unicode: bool,
    pub artist_unicode: bool,
    pub sidebar_hidden: bool,
    pub list_left: bool,
    pub controls_left: bool,
    pub caption: bool,
    pub debug: bool,
    pub discord: bool,
    pub discord_unicode: String,
    pub dynamic: bool,
    pub dim: f32,
    pub blur: f32,
    pub blur_style: String,
    pub direction: String,
    pub caption_position: String,
    pub list_width: f32,
    pub settings_open: bool,
    pub settings_width: f32,
    pub visualizer: visualizer::Settings,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: String,
    pub videos: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            path: None,
            last: None,
            favorites: HashSet::new(),
            sort: "title".into(),
            descending: false,
            title_unicode: false,
            artist_unicode: false,
            sidebar_hidden: false,
            list_left: false,
            controls_left: false,
            caption: true,
            debug: false,
            discord: true,
            discord_unicode: "app".into(),
            dynamic: true,
            dim: 0.,
            blur: 1.,
            blur_style: "none".into(),
            direction: "horizontal".into(),
            caption_position: "top-left".into(),
            list_width: 466.,
            settings_open: false,
            settings_width: 416.,
            visualizer: Default::default(),
            volume: 0.75,
            muted: false,
            shuffle: false,
            repeat: "off".into(),
            videos: true,
        }
    }
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("OsuMediaPlayer")
        .join("player.json")
}
pub fn cache_path() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("OsuMediaPlayer")
        .join("native-index")
}

impl Preferences {
    pub fn load(path: &Path) -> Self {
        let mut p: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                legacy::migrate(path).unwrap_or_default()
            }
            Err(_) => Self::default(),
        };
        p.volume = p.volume.clamp(0., 1.);
        p.list_width = p.list_width.clamp(466., 720.);
        p.settings_width = p.settings_width.clamp(416., 520.);
        p.blur = p.blur.clamp(1., 24.);
        p.dim = p.dim.clamp(0., 100.);
        if !SORTS.iter().any(|(k, _)| *k == p.sort) {
            p.sort = "title".into();
        }
        if !matches!(p.repeat.as_str(), "off" | "one" | "all") {
            p.repeat = "off".into();
        }
        if !matches!(
            p.blur_style.as_str(),
            "none" | "classic" | "frosted" | "focus" | "directional"
        ) {
            p.blur_style = "none".into();
        }
        if !matches!(p.discord_unicode.as_str(), "app" | "on" | "off") {
            p.discord_unicode = "app".into();
        }
        if !matches!(p.direction.as_str(), "horizontal" | "vertical") {
            p.direction = "horizontal".into();
        }
        if !matches!(
            p.caption_position.as_str(),
            "top-left"
                | "top-center"
                | "top-right"
                | "left-center"
                | "right-center"
                | "bottom-left"
                | "bottom-center"
                | "bottom-right"
        ) {
            p.caption_position = "top-left".into();
        }
        p.visualizer.sanitize();
        p
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
    pub fn title<'a>(&self, song: &'a Song) -> &'a str {
        if self.title_unicode
            && let Some(t) = song.title_unicode.as_deref().filter(|s| !s.is_empty())
        {
            t
        } else {
            &song.title
        }
    }
    pub fn artist<'a>(&self, song: &'a Song) -> &'a str {
        if self.artist_unicode
            && let Some(t) = song.artist_unicode.as_deref().filter(|s| !s.is_empty())
        {
            t
        } else {
            &song.artist
        }
    }
    pub fn export(&self, visualizer: bool) -> Value {
        if visualizer {
            json!({"type":"osu-media-player-visualizer","version":1,"settings":self.visualizer})
        } else {
            json!({"type":"osu-media-player-favorites","version":1,"favorites":self.favorites})
        }
    }
    pub fn import(&mut self, visualizer: bool, bytes: &[u8]) -> Result<()> {
        let doc: Value = serde_json::from_slice(bytes)?;
        ensure!(
            doc["type"] == self.export(visualizer)["type"] && doc["version"] == 1,
            "This file is not a supported export for these settings."
        );
        if visualizer {
            let defaults = serde_json::to_value(visualizer::Settings::default())?;
            ensure!(
                doc["settings"].as_object().is_some_and(|values| defaults
                    .as_object()
                    .unwrap()
                    .keys()
                    .all(|key| values.contains_key(key))),
                "The visualizer file contains invalid settings."
            );
            let mut settings: visualizer::Settings =
                serde_json::from_value(doc["settings"].clone())?;
            settings.sanitize();
            self.visualizer = settings;
        } else {
            let imported: HashSet<String> = serde_json::from_value(doc["favorites"].clone())?;
            ensure!(
                imported.iter().all(|s| !s.is_empty()),
                "The favorites file contains invalid song IDs."
            );
            self.favorites.extend(imported);
        }
        Ok(())
    }
    pub fn reset(&mut self) {
        *self = Self {
            path: self.path.take(),
            last: self.last.take(),
            favorites: std::mem::take(&mut self.favorites),
            settings_open: self.settings_open,
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfers_merge_and_validate() {
        let mut p = Preferences::default();
        p.favorites.insert("local".into());
        p.import(
            false,
            br#"{"type":"osu-media-player-favorites","version":1,"favorites":["new","new"]}"#,
        )
        .unwrap();
        assert_eq!(p.favorites.len(), 2);
        assert!(
            p.import(
                false,
                br#"{"type":"osu-media-player-favorites","version":1,"favorites":[""]}"#
            )
            .is_err()
        );
        assert!(
            p.import(
                true,
                br#"{"type":"osu-media-player-visualizer","version":1,"settings":{}}"#
            )
            .is_err()
        );
        let bytes = serde_json::to_vec(&p.export(true)).unwrap();
        p.import(true, &bytes).unwrap();
        assert!(p.import(false, &bytes).is_err());
        p.reset();
        assert_eq!(p.favorites.len(), 2);
    }
    #[test]
    fn invalid_ranges_are_clamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        fs::write(
            &path,
            br#"{"volume":50,"listWidth":3,"repeat":"unsupported"}"#,
        )
        .unwrap();
        let p = Preferences::load(&path);
        assert_eq!(
            (p.volume, p.list_width, p.repeat.as_str()),
            (1., 466., "off")
        );
    }
}
