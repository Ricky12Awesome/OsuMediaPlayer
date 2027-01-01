use crate::model::{Library, Song};
use anyhow::{Context, Result, ensure};
use bincode::Options as _;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

// The Rust half of the bridge sits beside reader.cpp, whose record layout it mirrors.
#[path = "realm/reader.rs"]
mod reader;

type Progress<'a> = dyn Fn(&[Arc<Song>], &[String]) + 'a;

// osu!lazer uses the same per-user data directory, including XDG_DATA_HOME on Linux.
pub fn default_path() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("osu")
}

pub fn resolve(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute(),
        "Choose an absolute osu!lazer directory path."
    );
    let ini = path.join("storage.ini");
    let contents = match fs::read_to_string(&ini) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(path.into()),
        Err(error) => return Err(error).with_context(|| format!("Reading {}", ini.display())),
    };
    for line in contents.trim_start_matches('\u{feff}').lines() {
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "FullPath"
        {
            let redirect = Path::new(value.trim());
            // osu! saves a blank path when its data goes back to the default directory.
            if redirect.as_os_str().is_empty() {
                break;
            }
            ensure!(
                redirect.is_absolute(),
                "FullPath in {} must be an absolute path.",
                ini.display()
            );
            return Ok(redirect.into());
        }
    }
    Ok(path.into())
}

pub fn load(
    path: &Path,
    cache_dir: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(&[Arc<Song>], &[String]),
) -> Result<Library> {
    let path = resolve(path)?;
    let root = path
        .canonicalize()
        .with_context(|| format!("Opening {}", path.display()))?;
    let database = root.join("client.realm");
    let before = stamp(&database)?;
    if let Some(library) = read_index(cache_dir, &before) {
        return Ok(library);
    }
    let library = reader::read(&root, &database, cancel, &progress)?;
    // osu! may have written to the database while we were reading.
    if stamp(&database).is_ok_and(|after| after == before) {
        let _ = write_index(cache_dir, &before, &library);
    }
    Ok(library)
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Stamp {
    path: Vec<u8>,
    file: [u64; 7],
}

fn stamp(path: &Path) -> Result<Stamp> {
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
        fn osu_realm_file_stamp(handle: *mut std::ffi::c_void, stamp: *mut u64) -> u32;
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

// Change the version whenever Song or Library is stored differently.
const CACHE: &str = "realm-songs-v6.bin";
const CACHES: &str = "realm-songs-";

pub fn cache_file(dir: &Path) -> PathBuf {
    dir.join(CACHE)
}

fn read_index(dir: &Path, stamp: &Stamp) -> Option<Library> {
    let file = File::open(cache_file(dir)).ok()?;
    let options = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(file.metadata().ok()?.len());
    let mut reader = BufReader::new(file);
    let indexed: Stamp = options.deserialize_from(&mut reader).ok()?;
    if indexed != *stamp {
        return None;
    }
    options.deserialize_from(reader).ok()
}

fn write_index(dir: &Path, stamp: &Stamp, library: &Library) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut writer = BufWriter::new(tempfile::NamedTempFile::new_in(dir)?);
    bincode::serialize_into(&mut writer, stamp)?;
    bincode::serialize_into(&mut writer, library)?;
    writer.into_inner()?.persist(cache_file(dir))?;
    // Earlier versions left indexes that nothing else would ever remove.
    for entry in fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        if name != CACHE && name.to_string_lossy().starts_with(CACHES) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_ini_redirects_unless_its_path_is_blank() -> Result<()> {
        let work = tempfile::tempdir()?;
        let ini = work.path().join("storage.ini");
        assert_eq!(resolve(work.path())?, work.path());
        for blank in ["FullPath = \r\n", "FullPath =", "Other = value"] {
            fs::write(&ini, blank)?;
            assert_eq!(resolve(work.path())?, work.path(), "{blank:?}");
        }
        let target = work.path().join("custom songs");
        fs::write(&ini, format!("\u{feff}FullPath = {}\r\n", target.display()))?;
        assert_eq!(resolve(work.path())?, target);
        fs::write(&ini, "FullPath = ../relative")?;
        assert!(resolve(work.path()).is_err());
        assert!(resolve(Path::new("relative")).is_err());
        Ok(())
    }

    fn copy_fixture(root: &Path) -> Result<PathBuf> {
        fs::create_dir_all(root)?;
        let database = root.join("client.realm");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/environment/client.realm"),
            &database,
        )?;
        Ok(database)
    }

    #[test]
    #[ignore = "requires the generated tests/environment fixture"]
    fn reads_and_caches_synthetic_realm() -> Result<()> {
        let work = tempfile::tempdir()?;
        let root = work.path().join("osu fixture é");
        copy_fixture(&root)?;
        let cache = work.path().join("cache");
        let cancel = AtomicBool::new(false);
        let cold = load(&root, &cache, &cancel, |_, _| {})?;
        let coral = cold
            .songs
            .iter()
            .find(|song| song.title == "Coral Circuit")
            .unwrap();
        assert_eq!(coral.artist, "Fixture Artist");
        assert_eq!(coral.duration, 10.0);
        assert_eq!(coral.bpm, 110.0);
        assert_eq!(coral.stars, 2.0);
        assert_eq!(coral.difficulty_count, 1);
        assert_eq!(coral.tags, ["coral", "fixture"]);
        assert_eq!(coral.audio.name, "set-1/audio.mp3");
        let background = coral.background.as_ref().unwrap();
        assert_eq!(background.name, "set-1/background.png");
        let video = coral.video.as_ref().unwrap();
        assert_eq!(video.file.name, "set-1/video.mp4");

        let emerald = cold.songs.iter();
        let mut emerald = emerald.filter(|song| song.storyboard.is_some());
        let emerald = emerald.next().filter(|_| emerald.next().is_none());
        let images = emerald.unwrap().images.iter();
        assert_eq!(
            images.map(|image| image.name.as_str()).collect::<Vec<_>>(),
            ["background.png", "sb/square.png"]
        );

        let azure = cold.songs.iter().find(|song| song.title == "Azure Orbit");
        let azure = azure.unwrap();
        assert_eq!(azure.difficulty_count, 3);
        // Realm returns them in any order, and the song takes the artwork of the first.
        let maps = azure.maps.iter().map(|map| {
            let background = map.background.as_ref().or(azure.background.as_ref());
            (
                map.name.as_str(),
                map.stars,
                background.unwrap().name.as_str(),
            )
        });
        assert_eq!(
            maps.collect::<Vec<_>>(),
            [
                ("Easy", 2.0, "set-3/background.png"),
                ("Hard", 4.0, "set-3/background.png"),
                ("Insane", 6.0, "set-3/insane.png"),
            ]
        );

        let stamp = stamp(&root.canonicalize()?.join("client.realm"))?;
        let cached = read_index(&cache, &stamp).unwrap();
        assert_eq!(bincode::serialize(&cold)?, bincode::serialize(&cached)?);
        Ok(())
    }

    #[test]
    fn stale_or_truncated_index_is_a_miss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let database = dir.path().join("client.realm");
        fs::write(&database, b"synthetic revision")?;
        let first = stamp(&database)?;
        let library = Library {
            collection_names: vec!["Empty".into()],
            songs: vec![Arc::new(Song {
                id: "cached".into(),
                ..Song::default()
            })],
        };
        fs::write(dir.path().join("realm-songs-v2.bin"), b"earlier version")?;
        write_index(dir.path(), &first, &library)?;
        let indexed = read_index(dir.path(), &first).unwrap();
        assert_eq!(indexed.songs[0].id, "cached");
        assert_eq!(indexed.collection_names, ["Empty"]);
        fs::write(&database, b"new revision")?;
        let second = stamp(&database)?;
        assert!(read_index(dir.path(), &second).is_none());
        write_index(dir.path(), &second, &Library::default())?;
        assert!(read_index(dir.path(), &first).is_none());
        assert!(read_index(dir.path(), &second).is_some());
        // Only the database and the index remain, without temporary files.
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        File::options()
            .write(true)
            .open(cache_file(dir.path()))?
            .set_len(5)?;
        assert!(read_index(dir.path(), &second).is_none());
        Ok(())
    }

    // Realm Core maintains backups next to a database. None of that may happen to osu!'s.
    #[test]
    #[ignore = "requires the generated tests/environment fixture"]
    fn loading_leaves_the_database_and_its_backups_alone() -> Result<()> {
        const NEWER: u8 = 25;
        const CURRENT: u8 = 24;
        const OLDER: u8 = 23;
        for format in [NEWER, CURRENT, OLDER] {
            let work = tempfile::tempdir()?;
            let database = copy_fixture(work.path())?;
            let mut bytes = fs::read(&database)?;
            assert_eq!(bytes[20..22], [CURRENT, CURRENT]);
            bytes[20..22].fill(format);
            fs::write(&database, &bytes)?;
            let year_ago =
                std::time::SystemTime::now() - std::time::Duration::from_secs(365 * 86_400);
            let backups =
                [CURRENT, 22].map(|v| work.path().join(format!("client.v{v}.backup.realm")));
            for backup in &backups {
                fs::write(backup, b"backup")?;
                fs::File::options()
                    .write(true)
                    .open(backup)?
                    .set_modified(year_ago)?;
            }

            let result = load(
                work.path(),
                &work.path().join("cache"),
                &AtomicBool::new(false),
                |_, _| {},
            );
            assert_eq!(result.is_ok(), format == CURRENT, "format {format}");
            assert!(fs::read(&database)? == bytes, "format {format}");
            for backup in &backups {
                assert_eq!(fs::read(backup)?, b"backup", "format {format}");
            }
            assert!(!work.path().join("client.v23.backup.realm").exists());
            assert!(!work.path().join("client.realm.backup-log").exists());
        }
        Ok(())
    }

    #[test]
    fn an_empty_database_stays_empty() -> Result<()> {
        let work = tempfile::tempdir()?;
        let database = work.path().join("client.realm");
        fs::write(&database, b"")?;
        let cache = work.path().join("cache");
        assert!(load(work.path(), &cache, &AtomicBool::new(false), |_, _| {}).is_err());
        assert_eq!(fs::metadata(&database)?.len(), 0);
        Ok(())
    }
}
