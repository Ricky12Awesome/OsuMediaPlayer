use serde::{Deserialize, Serialize};
use std::{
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
    pub audio_hash: String,
    pub background_hash: Option<String>,
    pub video_hash: Option<String>,
    pub video_offset: f64,
    pub online_id: Option<i64>,
    pub md5_hash: Option<String>,
    pub added_at: i64,
    pub date_added_at: i64,
    pub date_submitted_at: i64,
    pub date_ranked_at: i64,
    pub last_played_at: i64,
    pub beatmap_search: Vec<BeatmapSearchData>,
    pub audio_name: String,
    pub background_name: String,
    pub video_name: String,
    // Normalized by the first search that needs it.
    #[serde(skip)]
    pub search_text: OnceLock<String>,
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
pub struct BeatmapSearchData {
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
