use crate::query::norm;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub title_unicode: Option<String>,
    pub artist: String,
    pub artist_unicode: Option<String>,
    pub source: String,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub duration: f64,
    pub bpm: f64,
    pub stars: f64,
    pub realm_order: RealmOrder,
    pub difficulty_count: usize,
    pub audio: Asset,
    pub background: Option<Asset>,
    pub video: Option<Video>,
    /// The storyboard file that the song's maps share. Each map can add to it.
    pub storyboard: Option<Asset>,
    /// Every image a storyboard can show, sorted by `filename_key` relative to the maps.
    pub images: Arc<Vec<Asset>>,
    pub online_id: Option<i64>,
    pub md5_hash: Option<String>,
    pub added_at: i64,
    pub date_added_at: i64,
    pub date_submitted_at: i64,
    pub date_ranked_at: i64,
    pub last_played_at: i64,
    /// The song's difficulties, easiest first.
    pub maps: Vec<Map>,
    // Normalized by the first search that needs it.
    #[serde(skip)]
    pub search_text: OnceLock<SearchText>,
}

/// A stored file and the name it has in its beatmap set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub file: Asset,
    pub offset: f64,
}

#[derive(Clone, Debug)]
pub struct SearchText {
    pub song: String,
    /// The name of each map, in the order of the maps.
    pub maps: Vec<String>,
}

impl Song {
    // Published songs are shared, so change them only through here. The importer adds tags
    // and collections after a song may already have been searched.
    pub fn edit(song: &mut Arc<Self>) -> &mut Self {
        let song = Arc::make_mut(song);
        song.search_text.take();
        song
    }
    pub fn title(&self, unicode: bool) -> &str {
        localized(&self.title, self.title_unicode.as_deref(), unicode)
    }
    pub fn artist(&self, unicode: bool) -> &str {
        localized(&self.artist, self.artist_unicode.as_deref(), unicode)
    }
}

fn localized<'a>(plain: &'a str, unicode: Option<&'a str>, enabled: bool) -> &'a str {
    unicode
        .filter(|value| enabled && !value.is_empty())
        .unwrap_or(plain)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Map {
    /// The MD5 hash of its file, by which the preferences remember it.
    pub hash: String,
    /// The hash under which its file is stored.
    pub file: String,
    pub name: String,
    pub stars: f64,
    /// Its own background and video, where they are not the song's.
    pub background: Option<Asset>,
    pub video: Option<Video>,
    pub duration: f64,
    pub bpm: f64,
    pub last_played_at: i64,
    pub status: i64,
    pub user_tags: Vec<String>,
}

pub(crate) fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn media_path(root: &Path, hash: &str) -> Option<PathBuf> {
    valid_hash(hash).then(|| {
        root.join("files")
            .join(&hash[..1])
            .join(&hash[..2])
            .join(hash)
    })
}

/// A file name the way osu! compares them, whatever its case, slashes and detours.
pub(crate) fn filename_key(filename: &str) -> Cow<'_, str> {
    let relative = filename.strip_prefix('/').unwrap_or(filename);
    if filename == "/"
        || (filename.is_ascii()
            && !filename.contains('\\')
            && relative
                .strip_suffix('/')
                .unwrap_or(relative)
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..")))
    {
        return norm(filename);
    }
    let cleaned = filename.replace('\\', "/");
    let absolute = cleaned.starts_with('/');
    let mut parts = Vec::new();
    for part in cleaned.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            part => parts.push(part),
        }
    }
    let mut normalized = parts.join("/");
    if absolute {
        normalized.insert(0, '/');
    } else if normalized.is_empty() {
        normalized.push('.');
    }
    if cleaned.ends_with('/') && normalized != "/" {
        normalized.push('/');
    }
    norm(&normalized).into_owned().into()
}

// Realm orders beatmaps before grouping duplicate audio. The sort keys can
// differ from the values displayed for the group, e.g. its longest duration.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RealmOrder {
    pub collection: usize,
    pub stars: f64,
    pub added: i64,
    pub tags: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    pub songs: Vec<Arc<Song>>,
    pub collection_names: Vec<String>,
}
