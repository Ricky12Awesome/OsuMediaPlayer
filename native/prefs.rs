use crate::{
    artwork::{Blur, BlurStyle, Direction},
    model::{Asset, Map, Song, Video},
    visualizer,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    #[default]
    Title,
    Artist,
    Added,
    DateAdded,
    DateSubmitted,
    DateRanked,
    LastPlayed,
    Duration,
    Bpm,
    Stars,
    Collection,
    Tags,
}

impl Sort {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Title, "Title"),
        (Self::Artist, "Artist"),
        (Self::Added, "Last updated"),
        (Self::DateAdded, "Date added"),
        (Self::DateSubmitted, "Date submitted"),
        (Self::DateRanked, "Date ranked"),
        (Self::LastPlayed, "Last played"),
        (Self::Duration, "Length"),
        (Self::Bpm, "BPM"),
        (Self::Stars, "Difficulty"),
        (Self::Collection, "Collection"),
        (Self::Tags, "Tags"),
    ];

    /// Dates start with the newest song.
    pub fn starts_descending(self) -> bool {
        matches!(
            self,
            Self::Added
                | Self::DateAdded
                | Self::DateSubmitted
                | Self::DateRanked
                | Self::LastPlayed
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Whether Discord shows Unicode names, or does the same as the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiscordUnicode {
    #[default]
    App,
    On,
    Off,
}

impl DiscordUnicode {
    pub const ALL: &[(Self, &str)] = &[
        (Self::App, "Same as app"),
        (Self::On, "On"),
        (Self::Off, "Off"),
    ];

    pub fn enabled(self, app: bool) -> bool {
        match self {
            Self::App => app,
            Self::On => true,
            Self::Off => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptionPosition {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    RightCenter,
    BottomRight,
    BottomCenter,
    BottomLeft,
    LeftCenter,
}

impl CaptionPosition {
    const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::RightCenter,
        Self::BottomRight,
        Self::BottomCenter,
        Self::BottomLeft,
        Self::LeftCenter,
    ];

    /// The anchor as fractions of the stage, measured from its top left corner.
    pub fn anchor(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (0., 0.),
            Self::TopCenter => (0.5, 0.),
            Self::TopRight => (1., 0.),
            Self::RightCenter => (1., 0.5),
            Self::BottomRight => (1., 1.),
            Self::BottomCenter => (0.5, 1.),
            Self::BottomLeft => (0., 1.),
            Self::LeftCenter => (0., 0.5),
        }
    }

    pub fn nearest(x: f32, y: f32) -> Self {
        let distance = |position: Self| {
            let (ax, ay) = position.anchor();
            (x - ax).hypot(y - ay)
        };
        Self::ALL
            .into_iter()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .unwrap_or_default()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub path: Option<PathBuf>,
    pub last: Option<String>,
    pub favorites: HashSet<String>,
    /// The hash of the map picked for each song.
    pub picked_maps: HashMap<String, String>,
    pub sort: Sort,
    pub descending: bool,
    pub title_unicode: bool,
    pub artist_unicode: bool,
    pub sidebar_hidden: bool,
    pub list_left: bool,
    pub controls_left: bool,
    pub caption: bool,
    pub debug: bool,
    pub discord: bool,
    pub discord_unicode: DiscordUnicode,
    pub dynamic: bool,
    pub dim: f32,
    pub blur: f32,
    pub blur_style: BlurStyle,
    pub direction: Direction,
    pub caption_position: CaptionPosition,
    /// Whether the background fills the window and shows through the panels over it.
    pub see_through: bool,
    pub panel_opacity: f32,
    pub panel_blur: f32,
    pub list_width: f32,
    /// Whether the song list has a map list under it, and whether that is folded away.
    pub maps: bool,
    pub maps_hidden: bool,
    pub maps_height: f32,
    pub settings_open: bool,
    pub settings_width: f32,
    #[serde(deserialize_with = "lenient_field")]
    pub visualizer: visualizer::Settings,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub videos: bool,
    pub storyboards: bool,
}

/// The narrowest and widest a docked panel can be dragged.
pub const LIST_WIDTH: (f32, f32) = (340., 720.);
pub const SETTINGS_WIDTH: (f32, f32) = (340., 520.);
/// The shortest and tallest the map list can be dragged.
pub const MAPS_HEIGHT: (f32, f32) = (110., 1200.);

impl Default for Preferences {
    fn default() -> Self {
        Self {
            path: None,
            last: None,
            favorites: HashSet::new(),
            picked_maps: HashMap::new(),
            sort: Sort::default(),
            descending: false,
            title_unicode: false,
            artist_unicode: false,
            sidebar_hidden: false,
            list_left: false,
            controls_left: false,
            caption: true,
            debug: false,
            discord: true,
            discord_unicode: DiscordUnicode::default(),
            dynamic: true,
            dim: 0.,
            blur: 1.,
            blur_style: BlurStyle::default(),
            direction: Direction::default(),
            caption_position: CaptionPosition::default(),
            see_through: true,
            panel_opacity: 75.,
            panel_blur: 32.,
            list_width: 440.,
            maps: true,
            maps_hidden: false,
            maps_height: 230.,
            settings_open: false,
            settings_width: 380.,
            visualizer: Default::default(),
            volume: 0.75,
            muted: false,
            shuffle: false,
            repeat: Repeat::default(),
            videos: true,
            storyboards: true,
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

/// Reads saved settings. If they don't fit as a whole, reads them one field at a
/// time, so an unfamiliar or damaged value resets itself and nothing around it.
fn lenient<T: Default + Serialize + DeserializeOwned>(saved: &Value) -> T {
    if let Ok(settings) = T::deserialize(saved) {
        return settings;
    }
    let mut fields = json!(T::default());
    for (name, value) in saved.as_object().into_iter().flatten() {
        let Some(field) = fields.get_mut(name) else {
            continue;
        };
        let default = std::mem::replace(field, value.clone());
        if T::deserialize(&fields).is_err() {
            fields[name] = default;
        }
    }
    T::deserialize(&fields).unwrap_or_default()
}

fn lenient_field<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Serialize + DeserializeOwned,
{
    Value::deserialize(deserializer).map(|saved| lenient(&saved))
}

impl Preferences {
    pub fn load(path: &Path) -> Self {
        let mut p: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(|saved| lenient(&saved))
            .unwrap_or_default();
        p.volume = p.volume.clamp(0., 1.);
        p.list_width = p.list_width.clamp(LIST_WIDTH.0, LIST_WIDTH.1);
        p.settings_width = p.settings_width.clamp(SETTINGS_WIDTH.0, SETTINGS_WIDTH.1);
        p.maps_height = p.maps_height.clamp(MAPS_HEIGHT.0, MAPS_HEIGHT.1);
        p.blur = p.blur.clamp(1., 24.);
        p.dim = p.dim.clamp(0., 100.);
        p.panel_opacity = p.panel_opacity.clamp(0., 100.);
        p.panel_blur = p.panel_blur.clamp(0., 64.);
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
    pub fn background_blur(&self) -> Blur {
        Blur {
            amount: self.blur,
            style: self.blur_style,
            direction: self.direction,
            glass: if self.panel_tint() < 1. {
                self.panel_blur
            } else {
                0.
            },
        }
    }
    /// How much of a panel's own color covers the background behind it.
    pub fn panel_tint(&self) -> f32 {
        if self.see_through {
            self.panel_opacity / 100.
        } else {
            1.
        }
    }
    pub fn title<'a>(&self, song: &'a Song) -> &'a str {
        song.title(self.title_unicode)
    }
    pub fn artist<'a>(&self, song: &'a Song) -> &'a str {
        song.artist(self.artist_unicode)
    }
    /// The map picked for a song, unless the song no longer has it.
    pub fn picked<'a>(&self, song: &'a Song) -> Option<&'a Map> {
        let hash = self.picked_maps.get(&song.id)?;
        song.maps.iter().find(|map| map.hash == *hash)
    }
    /// The map the visualizer follows. The hardest one keeps closest to the music, so it
    /// stands in until one is picked.
    pub fn charted<'a>(&self, song: &'a Song) -> Option<&'a Map> {
        self.picked(song).or(song.maps.last())
    }
    pub fn background<'a>(&self, song: &'a Song) -> Option<&'a Asset> {
        let own = self.picked(song).and_then(|map| map.background.as_ref());
        own.or(song.background.as_ref())
    }
    pub fn video<'a>(&self, song: &'a Song) -> Option<&'a Video> {
        let own = self.picked(song).and_then(|map| map.video.as_ref());
        own.or(song.video.as_ref())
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
            // Settings that an earlier version did not have yet keep their defaults.
            let known = serde_json::to_value(visualizer::Settings::default())?;
            ensure!(
                doc["settings"]
                    .as_object()
                    .is_some_and(|values| values.keys().any(|key| known.get(key).is_some())),
                "The visualizer file contains invalid settings."
            );
            self.visualizer = lenient(&doc["settings"]);
            self.visualizer.sanitize();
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
            picked_maps: std::mem::take(&mut self.picked_maps),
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
        // An earlier version exported the settings that it had.
        let mut earlier = p.export(true);
        let settings = earlier["settings"].as_object_mut().unwrap();
        settings.remove("followMap");
        settings.insert("gap".into(), 7.into());
        p.visualizer.follow_map = false;
        let bytes = serde_json::to_vec(&earlier).unwrap();
        p.import(true, &bytes).unwrap();
        assert!(p.visualizer.follow_map && p.visualizer.gap == 7.);
        p.reset();
        assert_eq!(p.favorites.len(), 2);
    }
    #[test]
    fn invalid_ranges_are_clamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        fs::write(
            &path,
            br#"{"volume":50,"listWidth":3,"mapsHeight":1e9,"panelOpacity":-5,"panelBlur":900}"#,
        )
        .unwrap();
        let p = Preferences::load(&path);
        assert_eq!((p.volume, p.list_width), (1., LIST_WIDTH.0));
        assert_eq!(p.maps_height, MAPS_HEIGHT.1);
        assert_eq!((p.panel_opacity, p.panel_blur), (0., 64.));
    }
    #[test]
    fn nothing_is_blurred_for_panels_that_hide_it() {
        let mut p = Preferences {
            see_through: true,
            panel_opacity: 99.,
            panel_blur: 20.,
            ..Preferences::default()
        };
        assert_eq!(p.background_blur().glass, 20.);
        p.panel_opacity = 100.;
        assert_eq!(p.background_blur().glass, 0.);
        p.panel_opacity = 50.;
        p.see_through = false;
        assert_eq!((p.background_blur().glass, p.panel_tint()), (0., 1.));
    }
    #[test]
    fn a_picked_map_survives_a_restart_and_shows_its_own_media() {
        let asset = |name: &str| Asset {
            name: name.into(),
            hash: name.into(),
        };
        let map = |hash: &str, background: Option<&str>| Map {
            hash: hash.into(),
            background: background.map(asset),
            ..Map::default()
        };
        let mut song = Song {
            id: "song".into(),
            background: Some(asset("shared")),
            video: Some(Video::default()),
            maps: vec![map("plain", None), map("special", Some("own"))],
            ..Song::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        let mut p = Preferences::default();
        assert!(p.picked(&song).is_none());
        for (hash, background) in [("special", "own"), ("plain", "shared")] {
            p.picked_maps.insert("song".into(), hash.into());
            p.reset();
            p.save(&path).unwrap();
            p = Preferences::load(&path);
            assert_eq!(p.picked(&song).unwrap().hash, hash);
            assert_eq!(p.background(&song).unwrap().name, background);
            assert_eq!(p.video(&song), song.video.as_ref());
        }
        // An update can replace the map.
        song.maps.remove(0);
        assert!(p.picked(&song).is_none());
        assert_eq!(p.background(&song).unwrap().name, "shared");
    }
    #[test]
    fn unfamiliar_values_reset_only_themselves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        fs::write(
            &path,
            br#"{
                "favorites": ["kept"], "sort": "dateAdded", "repeat": "sometimes",
                "volume": "loud", "captionPosition": "bottom-right", "removedSetting": 1,
                "visualizer": {"style": "spiral", "mode": "energy", "gap": 3, "lineThickness": null}
            }"#,
        )
        .unwrap();
        let p = Preferences::load(&path);
        let defaults = Preferences::default();
        assert!(p.favorites.contains("kept"));
        assert_eq!(p.sort, Sort::DateAdded);
        assert_eq!(p.repeat, Repeat::Off);
        assert_eq!(p.volume, defaults.volume);
        assert_eq!(p.caption_position, CaptionPosition::BottomRight);
        let v = &p.visualizer;
        assert_eq!(v.style, defaults.visualizer.style);
        assert_eq!(v.mode, visualizer::Mode::Energy);
        assert_eq!(v.gap, 3.);
        assert_eq!(v.line_thickness, defaults.visualizer.line_thickness);
    }
    #[test]
    fn captions_snap_to_the_nearest_anchor() {
        for position in CaptionPosition::ALL {
            let (x, y) = position.anchor();
            assert_eq!(CaptionPosition::nearest(x, y), position);
        }
        assert_eq!(
            CaptionPosition::nearest(0.95, 0.45),
            CaptionPosition::RightCenter
        );
    }
    #[test]
    fn every_saved_choice_of_earlier_releases_loads() {
        for (key, values) in [
            (
                "sort",
                "title artist added dateAdded dateSubmitted dateRanked lastPlayed duration bpm \
                 stars collection tags",
            ),
            ("repeat", "off one all"),
            ("discordUnicode", "app on off"),
            ("blurStyle", "none classic frosted focus directional"),
            ("direction", "horizontal vertical"),
            (
                "captionPosition",
                "top-left top-center top-right left-center right-center bottom-left \
                 bottom-center bottom-right",
            ),
        ] {
            for value in values.split_whitespace() {
                let loaded: Preferences = lenient(&json!({ key: value }));
                let saved = serde_json::to_value(&loaded).unwrap();
                assert_eq!(saved[key], value, "{key}");
            }
        }
    }
}
