use super::Progress;
use crate::{
    model::{Asset, Library, Map, RealmOrder, Song, Video, media_path, valid_hash},
    query::{norm, sort_key},
};
use anyhow::{Context, Result, bail, ensure};
use bincode::Options as _;
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::{CString, c_char, c_int, c_void},
    fs::File,
    io::{BufRead, BufReader, Read},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Callback = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, usize) -> c_int;

unsafe extern "C" {
    fn osu_realm_read(path: *const c_char, emit: Callback, context: *mut c_void);
}

// Kinds of records, in the order of `Kind` in reader.cpp.
const COLLECTIONS: c_int = 0;
const SET: c_int = 1;
const MAP: c_int = 2;
const PULSE: c_int = 3;
const ERROR: c_int = 4;

#[derive(Deserialize)]
struct Collection<'a> {
    #[serde(borrow)]
    name: &'a str,
    hashes: Vec<&'a str>,
}

// The skipped fields index `files` once a set has been decoded.
#[derive(Deserialize)]
#[cfg_attr(test, derive(Default, serde::Serialize))]
struct Set {
    key: i64,
    online_id: i64,
    added: i64,
    submitted: i64,
    ranked: i64,
    remaining: usize,
    files: Vec<Asset>,
    #[serde(skip)]
    names: HashMap<String, usize>,
    #[serde(skip)]
    directories: HashMap<String, String>,
    #[serde(skip)]
    videos: Vec<usize>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Default, serde::Serialize))]
struct Beatmap<'a> {
    set: i64,
    hash: &'a str,
    md5: &'a str,
    online_md5: &'a str,
    name: &'a str,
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

impl Set {
    fn index_files(&mut self) {
        for mut asset in std::mem::take(&mut self.files) {
            if asset.name.is_empty() || !valid_hash(&asset.hash) {
                continue;
            }
            asset.hash.make_ascii_lowercase();
            let key = filename_key(&asset.name).into_owned();
            if key.ends_with(".osu") {
                self.directories
                    .insert(asset.hash.clone(), directory(&key).into());
            }
            // The last file with a name replaces earlier ones.
            let index = *self.names.entry(key).or_insert(self.files.len());
            if index == self.files.len() {
                self.files.push(asset);
            } else {
                self.files[index] = asset;
            }
        }
        self.videos = (0..self.files.len())
            .filter(|&index| is_video(&self.files[index].name))
            .collect();
    }

    fn asset(&self, directory: &str, name: &str) -> Option<&Asset> {
        let index = if directory == "." && !name.is_empty() && !name.starts_with(['/', '\\']) {
            self.names.get(filename_key(name).as_ref())
        } else {
            self.names
                .get(filename_key(&format!("{directory}/{name}")).as_ref())
                .or_else(|| self.names.get(filename_key(name).as_ref()))
        };
        index.map(|&index| &self.files[index])
    }

    fn fallback_video(&self, dir: &str) -> Option<&Asset> {
        let videos = || self.videos.iter().map(|&index| &self.files[index]);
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
    sets: HashMap<i64, Set>,
    collections: HashMap<String, Vec<(String, usize)>>,
    collection_names: Vec<String>,
    indices: HashMap<String, usize>,
    songs: Vec<Arc<Song>>,
    guessed_videos: HashSet<usize>,
}

impl<'a> Reader<'a> {
    fn new(root: &'a Path, cancel: &'a AtomicBool, progress: &'a Progress<'a>) -> Self {
        Self {
            root,
            cancel,
            progress,
            sets: HashMap::new(),
            collections: HashMap::new(),
            collection_names: Vec::new(),
            indices: HashMap::new(),
            songs: Vec::new(),
            guessed_videos: HashSet::new(),
        }
    }

    fn record(&mut self, kind: c_int, bytes: &[u8]) -> Result<()> {
        ensure!(
            !self.cancel.load(Ordering::Relaxed),
            "Song list load cancelled"
        );
        match kind {
            COLLECTIONS => self.index_collections(decode(bytes)?),
            SET => {
                let mut set: Set = decode(bytes)?;
                set.index_files();
                self.sets.insert(set.key, set);
            }
            MAP => {
                let map: Beatmap<'_> = decode(bytes)?;
                let mut set = self
                    .sets
                    .remove(&map.set)
                    .context("A beatmap arrived without its set")?;
                self.add_map(&set, &map);
                // Maps without metadata are counted but never arrive, so this is an upper bound.
                set.remaining = set.remaining.saturating_sub(1);
                if set.remaining > 0 {
                    self.sets.insert(set.key, set);
                }
            }
            PULSE => (self.progress)(&self.songs, &self.collection_names),
            ERROR => bail!("{}", String::from_utf8_lossy(bytes)),
            _ => bail!("Invalid Realm reader record"),
        }
        Ok(())
    }

    fn index_collections(&mut self, mut collections: Vec<Collection<'_>>) {
        collections.sort_by_cached_key(|collection| sort_key(collection.name.trim()).into_owned());
        let mut position = 0;
        for collection in collections {
            let name = collection.name.trim();
            if name.is_empty() {
                continue;
            }
            // Names that differ only by case sort as equals, so a repeat may not be adjacent.
            push_unique(&mut self.collection_names, name);
            for hash in collection.hashes.into_iter().filter(|h| !h.is_empty()) {
                self.collections
                    .entry(hash.to_ascii_lowercase())
                    .or_default()
                    .push((name.to_owned(), position));
                position += 1;
            }
        }
    }

    fn add_map(&mut self, set: &Set, map: &Beatmap<'_>) {
        let hash = norm(map.hash);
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
        let index = *self.indices.entry(id.clone()).or_insert(self.songs.len());
        let first = index == self.songs.len();
        if first {
            let title_unicode = nonempty(map.title_unicode);
            let artist_unicode = nonempty(map.artist_unicode);
            let song = Song {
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
                audio: audio.clone(),
                online_id: (set.online_id > 0).then_some(set.online_id),
                bpm: map.bpm,
                realm_order: RealmOrder {
                    collection: usize::MAX,
                    stars: map.stars,
                    added: map.added,
                    tags: map.tags.into(),
                },
                ..Song::default()
            };
            self.songs.push(Arc::new(song));
        }
        // A published batch may still be visible while we group another difficulty.
        let song = Song::edit(&mut self.songs[index]);
        // Some difficulties do not name the set's video. Until one does, show the likeliest
        // file, because only a difficulty that names it knows its offset. A set with several
        // videos can have another one for each difficulty.
        let unnamed = first || self.guessed_videos.contains(&index);
        let mut video = None;
        if (unnamed || set.videos.len() > 1)
            && let Some(guess) = set.fallback_video(dir)
        {
            video = media_path(self.root, &hash)
                .and_then(|path| read_event(&path))
                .and_then(|(name, offset)| {
                    let file = set.asset(dir, &name)?.clone();
                    Some(Video { file, offset })
                })
                .filter(|video| is_video(&video.file.name));
            if unnamed && video.is_some() {
                self.guessed_videos.remove(&index);
                song.video.clone_from(&video);
            } else if first {
                self.guessed_videos.insert(index);
                song.video = Some(Video {
                    file: guess.clone(),
                    offset: 0.0,
                });
            }
        }
        if song.background.is_none() {
            song.background = background.cloned();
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
        let order = &mut song.realm_order;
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
        song.maps.push(Map {
            hash: [map.md5, map.hash]
                .into_iter()
                .find(|hash| !hash.is_empty())
                .unwrap_or_default()
                .to_ascii_lowercase(),
            name: map.name.into(),
            stars: map.stars,
            background: background
                .filter(|asset| {
                    let shared = song.background.as_ref();
                    shared.is_some_and(|shared| shared.hash != asset.hash)
                })
                .cloned(),
            video: video.filter(|video| song.video.as_ref() != Some(video)),
            duration: map.duration,
            bpm: map.bpm,
            last_played_at: map.played,
            status: map.status,
            user_tags,
        });
    }
}

struct Call<'a> {
    reader: Reader<'a>,
    outcome: std::thread::Result<Result<()>>,
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    kind: c_int,
    bytes: *const c_char,
    len: usize,
) -> c_int {
    // The synchronous native call passes back the same exclusive pointer.
    let call = unsafe { &mut *context.cast::<Call<'_>>() };
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes.cast(), len) }
    };
    // A panic must not unwind through the C++ frames.
    call.outcome = catch_unwind(AssertUnwindSafe(|| call.reader.record(kind, bytes)));
    matches!(call.outcome, Ok(Ok(()))).into()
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
) -> Result<Library> {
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
    let mut call = Call {
        reader: Reader::new(root, cancel, progress),
        outcome: Ok(Ok(())),
    };
    unsafe {
        osu_realm_read(path.as_ptr(), receive, std::ptr::from_mut(&mut call).cast());
    }
    let Call {
        mut reader,
        outcome,
    } = call;
    outcome
        .unwrap_or_else(|panic| resume_unwind(panic))
        .with_context(|| format!("Reading {}", database.display()))?;
    for song in &mut reader.songs {
        let song = Song::edit(song);
        for names in [&mut song.tags, &mut song.collections] {
            names.sort_by_cached_key(|name| sort_key(name).into_owned());
        }
        song.maps.sort_by(|a, b| a.stars.total_cmp(&b.stars));
    }
    Ok(Library {
        songs: reader.songs,
        collection_names: reader.collection_names,
    })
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

    fn feed(reader: &mut Reader<'_>, kind: c_int, record: &impl serde::Serialize) -> Result<()> {
        reader.record(kind, &bincode::serialize(record)?)
    }

    fn asset(name: &str, hash: char) -> Asset {
        Asset {
            name: name.into(),
            hash: hash.to_string().repeat(64),
        }
    }

    #[test]
    fn releases_assets_after_the_last_interleaved_difficulty() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let mut reader = Reader::new(Path::new("."), &cancel, &|_, _| {});
        let map = |set| Beatmap {
            set,
            audio: "audio.mp3",
            ..Beatmap::default()
        };
        for (key, remaining) in [(1, 2), (2, 1)] {
            let set = Set {
                key,
                online_id: key,
                remaining,
                files: vec![asset("Audio.mp3", 'a')],
                ..Set::default()
            };
            feed(&mut reader, SET, &set)?;
            feed(&mut reader, MAP, &map(key))?;
        }
        assert!(reader.sets.contains_key(&1));
        assert!(!reader.sets.contains_key(&2));
        let published = reader.songs.clone();
        feed(&mut reader, MAP, &map(1))?;
        assert!(reader.sets.is_empty());
        assert_eq!(reader.songs[0].difficulty_count, 2);
        assert_eq!(published[0].difficulty_count, 1);
        assert!(Arc::ptr_eq(&published[1], &reader.songs[1]));
        // A damaged database can list more beatmaps than it counted for the set.
        assert!(feed(&mut reader, MAP, &map(1)).is_err());
        Ok(())
    }

    #[test]
    fn a_later_difficulty_supplies_the_video_offset() -> Result<()> {
        let root = tempfile::tempdir()?;
        let hashes = ['1', '2', '3'].map(|digit| digit.to_string().repeat(64));
        for (hash, events) in
            hashes
                .iter()
                .zip(["", "Video,-750,\"named.avi\"", "Video,9000,\"other.mp4\""])
        {
            let path = media_path(root.path(), hash).unwrap();
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, format!("[Events]\n{events}\n"))?;
        }
        let cancel = AtomicBool::new(false);
        let mut reader = Reader::new(root.path(), &cancel, &|_, _| {});
        let files = [("audio.mp3", 'a'), ("other.mp4", 'b'), ("named.avi", 'c')];
        let set = Set {
            remaining: 3,
            files: files.map(|(name, hash)| asset(name, hash)).into(),
            ..Set::default()
        };
        feed(&mut reader, SET, &set)?;
        for (hash, expected) in hashes.iter().zip([
            ("other.mp4", 0.0),
            ("named.avi", -0.75),
            ("named.avi", -0.75),
        ]) {
            let map = Beatmap {
                hash,
                audio: "audio.mp3",
                ..Beatmap::default()
            };
            feed(&mut reader, MAP, &map)?;
            let song = &reader.songs[0];
            let video = song.video.as_ref().unwrap();
            assert_eq!((video.file.name.as_str(), video.offset), expected);
        }
        // Only the difficulty with another video than the song's has to keep it.
        let own = reader.songs[0].maps.iter().map(|map| {
            let video = map.video.as_ref()?;
            Some((video.file.name.as_str(), video.offset))
        });
        assert_eq!(
            own.collect::<Vec<_>>(),
            [None, None, Some(("other.mp4", 9.0))]
        );
        Ok(())
    }

    #[test]
    fn repeated_collection_names_share_one_entry() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let mut reader = Reader::new(Path::new("."), &cancel, &|_, _| {});
        let collections = [("Favs", "A"), ("favs", "b"), (" Favs ", "a"), (" ", "a")]
            .map(|(name, hash)| (name, vec![hash]))
            .to_vec();
        feed(&mut reader, COLLECTIONS, &collections)?;
        assert_eq!(reader.collection_names, ["Favs", "favs"]);
        assert_eq!(
            reader.collections["a"],
            [("Favs".into(), 0), ("Favs".into(), 2)]
        );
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
}
