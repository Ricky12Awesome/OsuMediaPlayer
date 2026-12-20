//! One-time import from the packaged Electron app's file:// origin.
use super::Preferences;
use rusty_leveldb::{DB, Options};
use serde_json::Value;
use std::{fs, path::Path};

pub(super) fn migrate(config: &Path) -> Option<Preferences> {
    let root = config.parent()?.parent()?;
    ["OsuMediaPlayer", "osu-media-player"]
        .into_iter()
        .find_map(|app| {
            let dir = root.join(app).join("Local Storage").join("leveldb");
            if !dir.join("CURRENT").is_file() {
                return None;
            }
            // LevelDB performs recovery on open. Only let it write to a private snapshot.
            let snapshot = tempfile::tempdir().ok()?;
            let mut remaining = 64_u64 * 1024 * 1024;
            for entry in fs::read_dir(&dir).ok()? {
                let entry = entry.ok()?;
                let name = entry.file_name();
                let text = name.to_str()?;
                if !(text == "CURRENT"
                    || text.starts_with("MANIFEST-")
                    || [".log", ".ldb", ".sst"]
                        .iter()
                        .any(|suffix| text.ends_with(suffix)))
                {
                    continue;
                }
                if !entry.file_type().ok()?.is_file() {
                    return None;
                }
                remaining = remaining.checked_sub(entry.metadata().ok()?.len())?;
                fs::copy(entry.path(), snapshot.path().join(name)).ok()?;
            }
            let mut db = DB::open(
                snapshot.path(),
                Options {
                    create_if_missing: false,
                    ..Default::default()
                },
            )
            .ok()?;
            read(&mut db)
        })
}

fn read(db: &mut DB) -> Option<Preferences> {
    let mut prefs = Preferences::default();
    let mut found = false;
    let mut value = |key: &str| -> Option<Value> {
        let bytes = db.get(format!("_file://\0\x01{key}").as_bytes())?;
        let (&encoding, bytes) = bytes.split_first()?;
        let text: String = match encoding {
            1 => bytes.iter().map(|&b| char::from(b)).collect(),
            0 if bytes.len().is_multiple_of(2) => String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect::<Vec<_>>(),
            )
            .ok()?,
            _ => return None,
        };
        serde_json::from_str(&text).ok()
    };
    macro_rules! copy {
        ($field:ident, $value:expr) => {
            if let Some(v) = $value.and_then(|v| serde_json::from_value(v).ok()) {
                prefs.$field = v;
                found = true;
            }
        };
    }
    copy!(path, value("song-list-path"));
    copy!(last, value("last-played-song"));
    copy!(favorites, value("favorites"));
    copy!(sort, value("sort"));
    copy!(descending, value("sort-descending"));
    copy!(title_unicode, value("show-title-unicode"));
    copy!(artist_unicode, value("show-artist-unicode"));
    copy!(sidebar_hidden, value("sidebar-hidden"));
    copy!(caption, value("show-now-playing-title-artist"));
    copy!(debug, value("debug-mode"));
    copy!(discord, value("discord-presence"));
    copy!(discord_unicode, value("discord-unicode"));
    copy!(dynamic, value("artwork-theme"));
    copy!(dim, value("background-dim"));
    copy!(blur, value("background-blur"));
    copy!(blur_style, value("background-blur-style"));
    copy!(direction, value("background-blur-direction"));
    copy!(caption_position, value("now-playing-position"));
    copy!(list_width, value("song-list-width"));
    copy!(settings_open, value("side-panel-open"));
    copy!(settings_width, value("side-panel-width"));
    copy!(visualizer, value("visualizer-settings"));
    prefs.list_left = value("song-list-position")
        .as_ref()
        .is_some_and(|v| v == "left");
    prefs.controls_left = value("transport-layout")
        .as_ref()
        .is_some_and(|v| v == "controls-left");
    if prefs.blur == 0. {
        prefs.blur_style = "none".into();
    }
    if let Some(settings) = value("playback-settings") {
        copy!(volume, settings.get("volume").cloned());
        copy!(muted, settings.get("muted").cloned());
        copy!(shuffle, settings.get("shuffle").cloned());
        copy!(repeat, settings.get("repeat").cloned());
        copy!(videos, settings.get("playVideos").cloned());
    }
    found.then_some(prefs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_app_origin_once_without_changing_leveldb() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("OsuMediaPlayer");
        let profile = app.join("Local Storage/leveldb");
        fs::create_dir_all(&profile).unwrap();
        let mut db = DB::open(&profile, Options::default()).unwrap();
        let encoded: Vec<u8> = std::iter::once(0)
            .chain(r#"["音楽","Café"]"#.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        db.put(b"_file://\0\x01favorites", &encoded).unwrap();
        db.put(
            b"_file://\0\x01playback-settings",
            b"\x01{\"volume\":0.2,\"playVideos\":false}",
        )
        .unwrap();
        db.put(b"_https://example.com\0\x01sort", b"\x01\"artist\"")
            .unwrap();
        db.flush().unwrap();
        let path = app.join("player.json");
        let mut p = Preferences::load(&path);
        assert!(p.favorites.contains("音楽") && p.favorites.contains("Café"));
        assert_eq!((p.volume, p.videos, p.sort.as_str()), (0.2, false, "title"));
        p.volume = 0.8;
        p.save(&path).unwrap();
        assert_eq!(Preferences::load(&path).volume, 0.8);
        assert_eq!(&db.get(b"_file://\0\x01favorites").unwrap()[..], &encoded);
    }
}

#[test]
fn electron_fixture_import() {
    let Some(profile) = std::env::var_os("OMP_FAKE_ELECTRON") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("OsuMediaPlayer");
    let leveldb = app.join("Local Storage/leveldb");
    fs::create_dir_all(&leveldb).unwrap();
    for file in fs::read_dir(Path::new(&profile).join("Local Storage/leveldb")).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), leveldb.join(file.file_name())).unwrap();
    }
    let migrated = Preferences::load(&app.join("player.json"));
    assert!(migrated.settings_open);
    assert_eq!(
        migrated.path.unwrap(),
        std::path::absolute("tests/environment").unwrap()
    );
}
