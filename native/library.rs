use crate::model::{Library, Song, media_path};
use std::sync::Arc;
type Progress<'a> = dyn Fn(&[Arc<Song>], &[String]) + 'a;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[path = "realm/reader.rs"]
mod reader;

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

pub fn cache_file(dir: &Path) -> PathBuf {
    reader::cache_file(dir)
}

pub fn load(
    path: &Path,
    cache_dir: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(&[Arc<Song>], &[String]),
) -> Result<Library> {
    check_cancel(cancel)?;
    let path = resolve(path)?;
    let path = path
        .canonicalize()
        .with_context(|| format!("Opening {}", path.display()))?;
    let database = path.join("client.realm");
    let stamp = reader::stamp(&database)?;
    if let Some((_, songs)) = reader::read_cache(cache_dir, &stamp)
        && reader::stamp(&database)? == stamp
    {
        check_cancel(cancel)?;
        return Ok(songs);
    }
    let (records, songs) = reader::read(&path, &database, cancel, &progress)?;
    check_cancel(cancel)?;
    if reader::stamp(&database).is_ok_and(|current| current == stamp) {
        let _ = reader::write_cache(cache_dir, &stamp, records, &songs);
    }
    check_cancel(cancel)?;
    Ok(songs)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Song list load cancelled");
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
        assert_eq!(coral.audio_name, "set-1/audio.mp3");
        assert_eq!(coral.background_name, "set-1/background.png");
        assert_eq!(coral.video_name, "set-1/video.mp4");

        let stamp = reader::stamp(&root.join("client.realm"))?;
        assert!(cache_file(&cache).is_file());
        let (records, cached) = reader::read_cache(&cache, &stamp).unwrap();
        assert!(records >= 4);
        assert_eq!(bincode::serialize(&cold)?, bincode::serialize(&cached)?);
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
