use super::{Progress, check_cancel, media_path};
use crate::model::{BeatmapSearchData, Library, RealmOrder, Song};
use crate::query::compare_names;
use anyhow::{Context, Result, bail, ensure};
use bincode::Options as _;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::{CString, c_char, c_int, c_void},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Read, Write},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use unicode_normalization::UnicodeNormalization;

type Callback = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, usize) -> c_int;

unsafe extern "C" {
    fn osu_realm_read(path: *const c_char, emit: Callback, context: *mut c_void) -> c_int;
}

#[derive(Deserialize)]
struct Collection {
    name: String,
    hashes: Vec<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct RawSet {
    key: i64,
    online_id: i64,
    added: i64,
    submitted: i64,
    ranked: i64,
    references: usize,
    files: Vec<Asset>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct Asset {
    name: String,
    hash: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Default, Serialize))]
struct Beatmap<'a> {
    set: i64,
    hash: &'a str,
    md5: &'a str,
    online_md5: &'a str,
    title: &'a str,
    title_unicode: &'a str,
    artist: &'a str,
    artist_unicode: &'a str,
    source: &'a str,
    tags: &'a str,
    audio: &'a str,
    background: &'a str,
    #[serde(borrow)]
    user_tags: Vec<&'a str>,
    duration: f64,
    bpm: f64,
    stars: f64,
    status: i64,
    added: i64,
    played: i64,
}

struct Set {
    online_id: i64,
    added: i64,
    submitted: i64,
    ranked: i64,
    remaining: usize,
    assets: Vec<Asset>,
    names: HashMap<String, usize>,
    directories: HashMap<String, String>,
    videos: Vec<usize>,
}

impl From<RawSet> for Set {
    fn from(raw: RawSet) -> Self {
        let mut set = Self {
            online_id: raw.online_id,
            added: raw.added,
            submitted: raw.submitted,
            ranked: raw.ranked,
            remaining: raw.references,
            assets: Vec::new(),
            names: HashMap::new(),
            directories: HashMap::new(),
            videos: Vec::new(),
        };
        for mut asset in raw.files {
            if asset.name.is_empty() || !valid_hash(&asset.hash) {
                continue;
            }
            asset.hash.make_ascii_lowercase();
            let key = filename_key(&asset.name);
            if key.ends_with(".osu") {
                set.directories
                    .insert(asset.hash.clone(), directory(&key).into());
            }
            let index = set
                .names
                .entry(key.into_owned())
                .or_insert(set.assets.len());
            if *index == set.assets.len() {
                set.assets.push(asset);
            } else {
                set.assets[*index] = asset;
            }
        }
        set.videos.extend(
            set.assets
                .iter()
                .enumerate()
                .filter_map(|(index, asset)| is_video(&asset.name).then_some(index)),
        );
        set
    }
}

impl Set {
    fn asset(&self, directory: &str, name: &str) -> Option<&Asset> {
        let index = if directory == "." && !name.is_empty() && !name.starts_with(['/', '\\']) {
            self.names.get(filename_key(name).as_ref())
        } else {
            self.names
                .get(filename_key(&format!("{directory}/{name}")).as_ref())
                .or_else(|| self.names.get(filename_key(name).as_ref()))
        };
        index.map(|&index| &self.assets[index])
    }

    fn fallback_video(&self, dir: &str) -> Option<&Asset> {
        let videos = || self.videos.iter().map(|&index| &self.assets[index]);
        videos()
            .find(|asset| directory(&filename_key(&asset.name)) == dir)
            .or_else(|| {
                let prefix = if dir == "." {
                    String::new()
                } else {
                    format!("{dir}/")
                };
                videos().find(|asset| filename_key(&asset.name).starts_with(&prefix))
            })
            .or_else(|| videos().next())
    }
}

struct Reader<'a> {
    root: &'a Path,
    cancel: &'a AtomicBool,
    progress: &'a Progress<'a>,
    records: usize,
    sets: HashMap<i64, Set>,
    collections: HashMap<String, Vec<(String, usize)>>,
    pending_collections: Vec<Collection>,
    collection_names: Vec<String>,
    indices: HashMap<String, usize>,
    songs: Vec<Arc<Song>>,
    events: HashMap<String, Option<(String, f64)>>,
    error: Option<anyhow::Error>,
    panic: Option<Box<dyn std::any::Any + Send>>,
}

impl Reader<'_> {
    fn record(&mut self, kind: c_int, bytes: &[u8]) -> Result<()> {
        check_cancel(self.cancel)?;
        match kind {
            0 => self.pending_collections.push(decode(bytes)?),
            1 => {
                if !self.pending_collections.is_empty() {
                    self.index_collections();
                }
                let set: RawSet = decode(bytes)?;
                self.sets.insert(set.key, set.into());
            }
            2 => {
                self.records += 1;
                let map: Beatmap<'_> = decode(bytes)?;
                let key = map.set;
                self.add_map(map);
                // Backlinks can include maps without metadata, so this is an upper bound.
                let set = self.sets.get_mut(&key).unwrap();
                set.remaining -= 1;
                if set.remaining == 0 {
                    self.sets.remove(&key);
                }
                if self.records.is_multiple_of(256) {
                    (self.progress)(&self.songs, &self.collection_names);
                }
            }
            3 => {}
            4 => bail!("{}", String::from_utf8_lossy(bytes)),
            _ => bail!("Invalid Realm reader record"),
        }
        Ok(())
    }

    fn index_collections(&mut self) {
        self.pending_collections
            .sort_by(|a, b| compare_names(a.name.trim(), b.name.trim()));
        let mut position = 0;
        for collection in self.pending_collections.drain(..) {
            let name = collection.name.trim();
            if name.is_empty() {
                continue;
            }
            if self.collection_names.last().is_none_or(|n| n != name) {
                self.collection_names.push(name.to_string());
            }
            for hash in collection.hashes.into_iter().filter(|h| !h.is_empty()) {
                self.collections
                    .entry(hash.to_ascii_lowercase())
                    .or_default()
                    .push((name.to_owned(), position));
                position += 1;
            }
        }
    }

    fn add_map(&mut self, map: Beatmap<'_>) {
        let set = &self.sets[&map.set];
        let hash = ascii_lowercase(map.hash);
        let dir = set
            .directories
            .get(hash.as_ref())
            .map_or(".", String::as_str);
        let Some(audio) = set.asset(dir, map.audio) else {
            return;
        };
        let background = set.asset(dir, map.background);
        let id = format!("{}-{}", set.online_id, audio.hash);
        let hashes = [map.md5, map.online_md5].map(str::to_ascii_lowercase);
        let index = self.indices.entry(id.clone()).or_insert(self.songs.len());
        if *index == self.songs.len() {
            let title_unicode = nonempty(map.title_unicode);
            let artist_unicode = nonempty(map.artist_unicode);
            let mut song = Song {
                id,
                title: nonempty(map.title)
                    .or_else(|| title_unicode.clone())
                    .unwrap_or_else(|| "Untitled".into()),
                title_unicode,
                artist: nonempty(map.artist)
                    .or_else(|| artist_unicode.clone())
                    .unwrap_or_else(|| "Unknown artist".into()),
                artist_unicode,
                source: map.source.into(),
                audio_hash: audio.hash.clone(),
                audio_name: audio.name.clone(),
                online_id: (set.online_id > 0).then_some(set.online_id),
                bpm: map.bpm,
                realm_order: Some(RealmOrder {
                    collection: usize::MAX,
                    stars: map.stars,
                    added: map.added,
                    tags: map.tags.into(),
                }),
                ..Song::default()
            };
            if let Some(fallback) = set.fallback_video(dir) {
                let event = self.events.entry(hash.to_string()).or_insert_with(|| {
                    media_path(self.root, &hash).and_then(|path| read_event(&path))
                });
                let referenced = event.as_ref().and_then(|(name, _)| set.asset(dir, name));
                let video = referenced
                    .filter(|asset| is_video(&asset.name))
                    .unwrap_or(fallback);
                song.video_hash = Some(video.hash.clone());
                song.video_name.clone_from(&video.name);
                if let (Some(_), Some((_, offset))) = (referenced, event) {
                    song.video_offset = *offset;
                }
            }
            self.songs.push(Arc::new(song));
        }
        // A published batch may still be visible while we group another difficulty.
        let song = Arc::make_mut(&mut self.songs[*index]);
        if song.background_hash.is_none()
            && let Some(asset) = background
        {
            song.background_hash = Some(asset.hash.clone());
            song.background_name.clone_from(&asset.name);
        }
        let user_tags: Vec<_> = map
            .user_tags
            .iter()
            .map(|tag| tag.trim().to_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect();
        for tag in map.tags.split_whitespace().map(str::to_lowercase) {
            push_unique(&mut song.tags, &tag);
        }
        for tag in &user_tags {
            push_unique(&mut song.tags, tag);
        }
        let order = song.realm_order.as_mut().unwrap();
        order.stars = order.stars.min(map.stars);
        order.added = order.added.min(map.added);
        if map.tags < order.tags.as_str() {
            order.tags = map.tags.to_string();
        }
        for hash in &hashes {
            if let Some(names) = self.collections.get(hash) {
                for (name, position) in names {
                    order.collection = order.collection.min(*position);
                    push_unique(&mut song.collections, name);
                }
            }
        }
        if song.md5_hash.is_none() {
            song.md5_hash = hashes.into_iter().find(|hash| !hash.is_empty());
        }
        song.duration = song.duration.max(map.duration);
        song.stars = song.stars.max(map.stars);
        song.added_at = song.added_at.max(map.added);
        song.date_added_at = song.date_added_at.max(set.added);
        song.date_submitted_at = song.date_submitted_at.max(set.submitted);
        song.date_ranked_at = song.date_ranked_at.max(set.ranked);
        song.last_played_at = song.last_played_at.max(map.played);
        song.difficulty_count += 1;
        song.beatmap_search.push(BeatmapSearchData {
            duration: map.duration,
            bpm: map.bpm,
            last_played_at: map.played,
            status: map.status,
            user_tags,
        });
    }
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    kind: c_int,
    bytes: *const c_char,
    len: usize,
) -> c_int {
    // The synchronous native call passes back the same exclusive Reader pointer.
    let reader = unsafe { &mut *context.cast::<Reader<'_>>() };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes.cast(), len) }
    };
    match catch_unwind(AssertUnwindSafe(|| reader.record(kind, bytes))) {
        Ok(Ok(())) => 1,
        Ok(Err(error)) => {
            reader.error = Some(error);
            0
        }
        Err(panic) => {
            reader.panic = Some(panic);
            0
        }
    }
}

// Opening a database registers us with a running osu!, so that it keeps the data we
// are reading. It also lets Realm Core initialize an empty file, and move an old backup
// over a database whose format it does not know. Reject both before Core sees them.
fn check_format(database: &Path) -> Result<()> {
    const SUPPORTED: u8 = 24;
    let mut header = [0; 24];
    let complete = File::open(database)?.read_exact(&mut header).is_ok();
    ensure!(
        complete && &header[16..20] == b"T-DB",
        "The file is empty or not a Realm database."
    );
    // Two format numbers follow the signature. The last byte selects the current one.
    let format = header[20 + usize::from(header[23] & 1)];
    ensure!(
        format == SUPPORTED,
        "The database uses Realm file format {format}. This version of OsuMediaPlayer reads format {SUPPORTED}."
    );
    Ok(())
}

pub(super) fn read(
    root: &Path,
    database: &Path,
    cancel: &AtomicBool,
    progress: &Progress<'_>,
) -> Result<(usize, Library)> {
    check_format(database).with_context(|| format!("Reading {}", database.display()))?;
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        CString::new(database.as_os_str().as_bytes())?
    };
    #[cfg(windows)]
    let path = CString::new(
        database
            .to_str()
            .context("Realm path must be valid Unicode on Windows")?,
    )?;
    let mut reader = Reader {
        root,
        cancel,
        progress,
        records: 0,
        sets: HashMap::new(),
        collections: HashMap::new(),
        pending_collections: vec![],
        collection_names: vec![],
        indices: HashMap::new(),
        songs: Vec::new(),
        events: HashMap::new(),
        error: None,
        panic: None,
    };
    let status = unsafe {
        osu_realm_read(
            path.as_ptr(),
            receive,
            std::ptr::from_mut(&mut reader).cast(),
        )
    };
    if let Some(panic) = reader.panic {
        resume_unwind(panic);
    }
    if let Some(error) = reader.error {
        return Err(error).with_context(|| format!("Reading {}", database.display()));
    }
    if status != 1 {
        bail!("Realm reader failed for {}", database.display());
    }
    reader.index_collections();
    for song in &mut reader.songs {
        if song.tags.len() > 1 || song.collections.len() > 1 {
            let song = Arc::make_mut(song);
            song.tags.sort_by(|a, b| compare_names(a, b));
            song.collections.sort_by(|a, b| compare_names(a, b));
        }
    }
    Ok((
        reader.records,
        Library {
            songs: reader.songs,
            collection_names: reader.collection_names,
        },
    ))
}

fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    Ok(bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(bytes.len() as u64)
        .deserialize(bytes)?)
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.into())
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.into());
    }
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn filename_key(filename: &str) -> Cow<'_, str> {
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
        return ascii_lowercase(filename);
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
    if normalized.is_ascii() {
        normalized.make_ascii_lowercase();
        normalized.into()
    } else {
        normalized.nfkc().collect::<String>().to_lowercase().into()
    }
}

fn ascii_lowercase(value: &str) -> Cow<'_, str> {
    if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        value.to_ascii_lowercase().into()
    } else {
        value.into()
    }
}

fn directory(path: &str) -> &str {
    path.trim_end_matches('/').rsplit_once('/').map_or(
        ".",
        |(dir, _)| {
            if dir.is_empty() { "/" } else { dir }
        },
    )
}

fn is_video(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "webm" | "ogv" | "mov" | "avi" | "flv" | "wmv" | "mpg" | "mpeg" | "mkv"
    )
}

fn read_event(path: &Path) -> Option<(String, f64)> {
    let mut events = false;
    let mut reader = BufReader::new(File::open(path).ok()?);
    let mut raw = Vec::new();
    while reader.read_until(b'\n', &mut raw).ok()? != 0 {
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim_start_matches('\u{feff}').trim();
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
            && !section.is_empty()
            && !section.contains(']')
        {
            events = section.eq_ignore_ascii_case("events");
        } else if events && let Some(event) = parse_event(line) {
            return Some(event);
        }
        raw.clear();
    }
    None
}

fn parse_event(line: &str) -> Option<(String, f64)> {
    use std::sync::OnceLock;
    static VIDEO: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = VIDEO.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)^(?:Video|1)\s*,\s*(-?[0-9]+(?:\.[0-9]+)?)\s*,\s*(?:"((?:[^"]|"")*)"|([^,]+))"#,
        )
        .unwrap()
    });
    let captures = pattern.captures(line)?;
    let offset = captures[1].parse::<f64>().ok()? / 1000.0;
    let name = captures
        .get(2)
        .or_else(|| captures.get(3))?
        .as_str()
        .replace("\"\"", "\"");
    let name = name.trim();
    (offset.is_finite() && !name.is_empty()).then(|| (name.into(), offset))
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Stamp {
    path: Vec<u8>,
    file: [u64; 7],
}

pub(super) fn stamp(path: &Path) -> Result<Stamp> {
    Ok(Stamp {
        path: path.as_os_str().as_encoded_bytes().into(),
        file: file_stamp(path).with_context(|| format!("Reading {}", path.display()))?,
    })
}

#[cfg(unix)]
fn file_stamp(path: &Path) -> std::io::Result<[u64; 7]> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path)?;
    Ok([
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.mtime() as u64,
        metadata.mtime_nsec() as u64,
        metadata.ctime() as u64,
        metadata.ctime_nsec() as u64,
    ])
}

#[cfg(windows)]
fn file_stamp(path: &Path) -> std::io::Result<[u64; 7]> {
    use std::os::windows::io::AsRawHandle;

    unsafe extern "C" {
        fn osu_realm_file_stamp(handle: *mut c_void, stamp: *mut u64) -> u32;
    }

    let file = File::open(path)?;
    let mut stamp = [0; 7];
    // The handle stays open and the native function writes exactly seven entries.
    let error = unsafe { osu_realm_file_stamp(file.as_raw_handle(), stamp.as_mut_ptr()) };
    if error != 0 {
        return Err(std::io::Error::from_raw_os_error(error as i32));
    }
    Ok(stamp)
}

const CACHE: &str = "realm-songs-v2.bin";

pub(super) fn cache_file(dir: &Path) -> std::path::PathBuf {
    dir.join(CACHE)
}

pub(super) fn read_cache(dir: &Path, stamp: &Stamp) -> Option<(usize, Library)> {
    let file = File::open(cache_file(dir)).ok()?;
    let options = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(file.metadata().ok()?.len());
    let mut reader = BufReader::new(file);
    let cached: Stamp = options.deserialize_from(&mut reader).ok()?;
    if cached != *stamp {
        return None;
    }
    options.deserialize_from(reader).ok()
}

pub(super) fn write_cache(
    dir: &Path,
    stamp: &Stamp,
    records: usize,
    songs: &Library,
) -> Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    let (path, file) = loop {
        let temp = dir.join(format!(
            ".{CACHE}.{}.{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| -> Result<()> {
        let mut writer = BufWriter::new(file);
        bincode::serialize_into(&mut writer, stamp)?;
        bincode::serialize_into(&mut writer, &(records, songs))?;
        writer.flush()?;
        drop(writer);
        fs::rename(&path, cache_file(dir))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_asset_paths_and_rejects_invalid_hashes() {
        assert_eq!(
            filename_key(r"folder\..\Nested\ＦＩＬＥ.mp3"),
            "nested/file.mp3"
        );
        assert!(matches!(filename_key("nested/file.mp3"), Cow::Borrowed(_)));
        assert_eq!(filename_key("/Nested/File.mp3/"), "/nested/file.mp3/");
        assert_eq!(filename_key("//Nested//File.mp3"), "/nested/file.mp3");
        assert_eq!(filename_key(""), ".");
        assert_eq!(filename_key("../"), "../");
        assert!(!valid_hash(&format!("../{}", "a".repeat(61))));
        assert!(valid_hash(&"aF".repeat(32)));
    }

    #[test]
    fn releases_assets_after_the_last_interleaved_difficulty() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let mut reader = Reader {
            root: Path::new("."),
            cancel: &cancel,
            progress: &|_, _| {},
            records: 0,
            sets: HashMap::new(),
            collections: HashMap::new(),
            pending_collections: vec![],
            collection_names: vec![],
            indices: HashMap::new(),
            songs: Vec::new(),
            events: HashMap::new(),
            error: None,
            panic: None,
        };
        for (key, references) in [(1, 2), (2, 1)] {
            reader.record(
                1,
                &bincode::serialize(&RawSet {
                    key,
                    online_id: key,
                    added: 0,
                    submitted: 0,
                    ranked: 0,
                    references,
                    files: vec![Asset {
                        name: "Audio.mp3".into(),
                        hash: "a".repeat(64),
                    }],
                })?,
            )?;
            reader.record(
                2,
                &bincode::serialize(&Beatmap {
                    set: key,
                    audio: "audio.mp3",
                    ..Beatmap::default()
                })?,
            )?;
        }
        assert!(reader.sets.contains_key(&1));
        assert!(!reader.sets.contains_key(&2));
        let published = reader.songs.clone();
        reader.record(
            2,
            &bincode::serialize(&Beatmap {
                set: 1,
                audio: "audio.mp3",
                ..Beatmap::default()
            })?,
        )?;
        assert!(reader.sets.is_empty());
        assert_eq!(reader.songs[0].difficulty_count, 2);
        assert_eq!(published[0].difficulty_count, 1);
        assert!(Arc::ptr_eq(&published[1], &reader.songs[1]));
        Ok(())
    }

    #[test]
    fn parses_signed_video_offsets_and_quoted_filenames() {
        assert_eq!(
            parse_event(r#"Video, -1250.5, "clips/My ""clip"", edit.mp4",0,0"#),
            Some(("clips/My \"clip\", edit.mp4".into(), -1.2505)),
        );
        assert_eq!(
            parse_event("1,250,plain.avi,0,0"),
            Some(("plain.avi".into(), 0.25))
        );
        assert_eq!(parse_event("Video,+250,plain.avi"), None);
        assert_eq!(parse_event("0,0,background.png"), None);
    }

    #[test]
    fn stale_or_truncated_cache_is_a_miss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let database = dir.path().join("client.realm");
        fs::write(&database, b"synthetic revision")?;
        let first = stamp(&database)?;
        write_cache(
            dir.path(),
            &first,
            3,
            &Library {
                collection_names: vec!["Empty".into()],
                songs: vec![Arc::new(Song {
                    id: "cached".into(),
                    ..Song::default()
                })],
            },
        )?;
        let (count, songs) = read_cache(dir.path(), &first).unwrap();
        assert_eq!(count, 3);
        assert_eq!(songs.songs[0].id, "cached");
        assert_eq!(songs.collection_names, ["Empty"]);
        fs::write(&database, b"new revision")?;
        let second = stamp(&database)?;
        assert!(read_cache(dir.path(), &second).is_none());
        write_cache(dir.path(), &second, 0, &Library::default())?;
        assert!(read_cache(dir.path(), &first).is_none());
        assert_eq!(read_cache(dir.path(), &second).unwrap().0, 0);
        OpenOptions::new()
            .write(true)
            .open(cache_file(dir.path()))?
            .set_len(5)?;
        assert!(read_cache(dir.path(), &second).is_none());
        Ok(())
    }
}
