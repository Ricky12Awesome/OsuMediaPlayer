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

pub fn default_path() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_default();
    if cfg!(target_os = "windows") {
        dirs::config_dir()
            .unwrap_or_else(|| home.join("AppData/Roaming"))
            .join("osu")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/osu")
    } else {
        home.join(".local/share/osu")
    }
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
    let path = resolve(path)?.canonicalize()?;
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
    fn reads_and_caches_synthetic_realm() -> Result<()> {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/environment");
        let database = fixture.join("client.realm");
        if !database.try_exists()? {
            eprintln!("Run npm run test:environment to generate the synthetic Realm fixture");
            return Ok(());
        }

        let work = tempfile::tempdir()?;
        let root = work.path().join("osu fixture é");
        fs::create_dir(&root)?;
        fs::copy(database, root.join("client.realm"))?;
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
}
