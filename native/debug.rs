use crate::model::{Song, media_path};
use std::{fs, path::Path};

mod clipboard;
use crate::player::probe;

pub use clipboard::copy_media;

pub fn rows(song: &Song, root: &Path) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut add = |label: &str, value: &str| {
        rows.push((
            label.to_owned(),
            if value.is_empty() { "none" } else { value }.to_owned(),
        ));
    };
    add(
        "online id",
        &song.online_id.map(|id| id.to_string()).unwrap_or_default(),
    );
    add("md5hash", song.md5_hash.as_deref().unwrap_or_default());
    add("title", &song.title);
    add(
        "title unicode",
        song.title_unicode.as_deref().unwrap_or_default(),
    );
    add("artist", &song.artist);
    add(
        "artist unicode",
        song.artist_unicode.as_deref().unwrap_or_default(),
    );
    add("tags", &song.tags.join(" "));

    for (kind, name, hash) in [
        ("audio", &song.audio_name, Some(song.audio_hash.as_str())),
        (
            "background",
            &song.background_name,
            song.background_hash.as_deref(),
        ),
        ("video", &song.video_name, song.video_hash.as_deref()),
    ] {
        let asset = hash.and_then(|hash| {
            let path = media_path(root, hash)?;
            let metadata = fs::metadata(&path).ok()?;
            if !metadata.is_file() {
                return None;
            }
            Some((path, hash, metadata.len()))
        });
        if asset.is_none() && kind != "audio" {
            add(kind, "");
            continue;
        }

        add(
            &format!("{kind} name"),
            asset
                .as_ref()
                .map_or("", |_| name.rsplit(['/', '\\']).next().unwrap_or(name)),
        );
        add(
            &format!("{kind} path"),
            &asset
                .as_ref()
                .map(|(path, _, _)| path.display().to_string())
                .unwrap_or_default(),
        );
        add(
            &format!("{kind} hash"),
            asset.as_ref().map_or("", |(_, hash, _)| *hash),
        );
        if kind == "background" {
            let resolution = asset.as_ref().and_then(|(path, _, _)| {
                image::ImageReader::open(path)
                    .ok()?
                    .with_guessed_format()
                    .ok()?
                    .into_dimensions()
                    .ok()
            });
            add("background resolution", &resolution_text(resolution, None));
        }
        add(
            &format!("{kind} file size"),
            &asset
                .as_ref()
                .map(|(_, _, size)| file_size(*size))
                .unwrap_or_default(),
        );
        if kind == "background" {
            continue;
        }

        let video = kind == "video";
        let probe = asset
            .as_ref()
            .and_then(|(path, _, _)| probe::read(path, video))
            .unwrap_or_default();
        if video {
            add(
                "video resolution@framerate",
                &resolution_text(probe.resolution, probe.fps),
            );
        }
        add(
            &format!("{kind} duration"),
            &probe.duration.map(duration).unwrap_or_default(),
        );
        if video {
            add("video codec", probe.codec.as_deref().unwrap_or_default());
            let bitrate = probe.bitrate.or_else(|| {
                let seconds = probe.duration.filter(|&seconds| seconds > 0.0)?;
                Some(asset.as_ref()?.2 as f64 * 8.0 / seconds)
            });
            add(
                "video bitrate",
                &bitrate.map(bitrate_text).unwrap_or_default(),
            );
            add("video source", "Original");
        }
    }
    rows
}

fn resolution_text(resolution: Option<(u32, u32)>, fps: Option<f64>) -> String {
    let Some((width, height)) = resolution else {
        return String::new();
    };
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
    let minutes = (seconds / 60.0).floor();
    format!("{minutes:.0}:{:06.3}", seconds - minutes * 60.0)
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
            tags: vec!["one".into(), "two".into()],
            ..Song::default()
        };
        let rows = rows(&song, Path::new("tests/environment"));
        for (label, value) in [
            ("title", "Example"),
            ("tags", "one two"),
            ("audio duration", "none"),
            ("background", "none"),
            ("video", "none"),
        ] {
            assert!(rows.contains(&(label.into(), value.into())));
        }
    }

    #[test]
    fn formats_media_metadata() {
        assert_eq!(file_size(1536), "1.5 KB");
        assert_eq!(duration(62.125), "1:02.125");
        assert_eq!(
            resolution_text(Some((640, 480)), Some(29.97)),
            "640x480@29.97"
        );
        assert_eq!(bitrate_text(2_500_000.0), "2.5 Mbps");
    }
}
