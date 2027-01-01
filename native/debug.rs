mod clipboard;

use crate::{
    model::{Asset, Song, Video, media_path},
    player::probe,
};
use std::{fs, path::Path};

pub use clipboard::copy_media;

/// Describes a song with the background and the video that are shown for it.
pub fn rows(
    song: &Song,
    background: Option<&Asset>,
    video: Option<&Video>,
    root: &Path,
) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut add = |label: &str, value: Option<String>| {
        let value = value.filter(|value| !value.is_empty());
        rows.push((label.to_owned(), value.unwrap_or_else(|| "none".into())));
    };
    add("online id", song.online_id.map(|id| id.to_string()));
    add("md5hash", song.md5_hash.clone());
    add("title", Some(song.title.clone()));
    add("title unicode", song.title_unicode.clone());
    add("artist", Some(song.artist.clone()));
    add("artist unicode", song.artist_unicode.clone());
    add("tags", Some(song.tags.join(" ")));

    for (kind, asset) in [
        ("audio", Some(&song.audio)),
        ("background", background),
        ("video", video.map(|video| &video.file)),
        ("storyboard", song.storyboard.as_ref()),
    ] {
        let file = asset.and_then(|asset| {
            let path = media_path(root, &asset.hash)?;
            let metadata = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
            Some((asset, path, metadata.len()))
        });
        let Some((Asset { name, hash }, path, bytes)) = file else {
            if kind == "audio" {
                // Every song needs audio, so list what is missing.
                for detail in ["name", "path", "hash", "file size", "duration"] {
                    add(&format!("audio {detail}"), None);
                }
            } else {
                add(kind, None);
            }
            continue;
        };

        let name = name.rsplit(['/', '\\']).next();
        add(&format!("{kind} name"), name.map(str::to_owned));
        add(&format!("{kind} path"), Some(path.display().to_string()));
        add(&format!("{kind} hash"), Some(hash.clone()));
        if kind == "background" {
            let resolution = image_size(&path).map(|size| resolution_text(size, None));
            add("background resolution", resolution);
        }
        add(&format!("{kind} file size"), Some(file_size(bytes)));
        if matches!(kind, "background" | "storyboard") {
            continue;
        }

        let video = kind == "video";
        let probe = probe::read(&path, video).unwrap_or_default();
        if video {
            let resolution = probe.resolution;
            add(
                "video resolution@framerate",
                resolution.map(|size| resolution_text(size, probe.fps)),
            );
        }
        add(&format!("{kind} duration"), probe.duration.map(duration));
        if video {
            let bitrate = probe.bitrate.or_else(|| {
                let seconds = probe.duration.filter(|&seconds| seconds > 0.0)?;
                Some(bytes as f64 * 8.0 / seconds)
            });
            add("video codec", probe.codec);
            add("video bitrate", bitrate.map(bitrate_text));
            add("video source", Some("Original".into()));
        }
    }
    rows
}

fn image_size(path: &Path) -> Option<(u32, u32)> {
    // Stored files have no extension to name their format.
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn resolution_text((width, height): (u32, u32), fps: Option<f64>) -> String {
    let mut value = format!("{width}x{height}");
    if let Some(fps) = fps {
        let fps = format!("{fps:.2}");
        value.push('@');
        value.push_str(fps.trim_end_matches('0').trim_end_matches('.'));
    }
    value
}

pub(crate) fn file_size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut amount = bytes as f64;
    let mut unit = 0;
    while amount >= 1024.0 && unit < units.len() - 1 {
        amount /= 1024.0;
        unit += 1;
    }
    let decimals = usize::from(unit > 0 && amount < 100.0);
    format!("{amount:.decimals$} {}", units[unit])
}

fn duration(seconds: f64) -> String {
    let millis = (seconds * 1000.0).round() as u64;
    let (minutes, millis) = (millis / 60_000, millis % 60_000);
    format!("{minutes}:{:02}.{:03}", millis / 1000, millis % 1000)
}

fn bitrate_text(bits: f64) -> String {
    let kilobits = bits / 1000.0;
    let (amount, unit) = if kilobits >= 1000.0 {
        (kilobits / 1000.0, "Mbps")
    } else {
        (kilobits, "kbps")
    };
    let decimals = usize::from(amount < 10.0);
    format!("{amount:.decimals$} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_media_keeps_metadata_rows() {
        let song = Song {
            title: "Example".into(),
            title_unicode: Some(String::new()),
            tags: vec!["one".into(), "two".into()],
            ..Song::default()
        };
        let background = Asset {
            name: "missing.png".into(),
            hash: "a".repeat(64),
        };
        let root = Path::new("tests/environment");
        let rows = rows(&song, Some(&background), None, root);
        let rows: Vec<_> = rows.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("online id", "none"),
                ("md5hash", "none"),
                ("title", "Example"),
                ("title unicode", "none"),
                ("artist", "none"),
                ("artist unicode", "none"),
                ("tags", "one two"),
                ("audio name", "none"),
                ("audio path", "none"),
                ("audio hash", "none"),
                ("audio file size", "none"),
                ("audio duration", "none"),
                ("background", "none"),
                ("video", "none"),
                ("storyboard", "none"),
            ]
        );
    }

    #[test]
    fn formats_media_metadata() {
        assert_eq!(file_size(1536), "1.5 KB");
        assert_eq!(duration(62.125), "1:02.125");
        assert_eq!(duration(119.9996), "2:00.000");
        assert_eq!(resolution_text((640, 480), Some(29.97)), "640x480@29.97");
        assert_eq!(resolution_text((640, 480), Some(30.0)), "640x480@30");
        assert_eq!(bitrate_text(2_500_000.0), "2.5 Mbps");
    }
}
