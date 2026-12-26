mod discord;

use std::{ffi::c_void, path::Path, time::Duration};

use async_channel::Sender;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};

use crate::{model::Song, prefs::Preferences};

/// The selected song and its playback state.
pub struct NowPlaying<'a> {
    pub song: &'a Song,
    pub artwork: Option<&'a Path>,
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
}

pub struct Services {
    media: Option<MediaControls>,
    metadata: Metadata,
    playback: Option<MediaPlayback>,
    discord: discord::Presence,
}

impl Services {
    pub fn new(hwnd: Option<*mut c_void>, sender: Sender<MediaControlEvent>) -> Self {
        let media = if cfg!(windows) && hwnd.is_none_or(|handle| handle.is_null()) {
            None
        } else {
            MediaControls::new(PlatformConfig {
                display_name: "OsuMediaPlayer",
                dbus_name: "OsuMediaPlayer",
                hwnd,
            })
            .and_then(|mut controls| {
                controls.attach(move |event| {
                    let _ = sender.try_send(event);
                })?;
                Ok(controls)
            })
            .ok()
        };
        Self {
            media,
            metadata: Metadata::default(),
            playback: None,
            discord: discord::Presence::default(),
        }
    }

    /// Publishes what changed since the last call. While playing, call this every second to
    /// keep the reported position current.
    pub fn update(&mut self, prefs: &Preferences, current: Option<NowPlaying>) {
        self.discord.update(
            current
                .as_ref()
                .filter(|current| prefs.discord && current.playing)
                .and_then(|current| discord::Playback::new(prefs, current)),
        );
        let Some(media) = self.media.as_mut() else {
            return;
        };
        let metadata = current
            .as_ref()
            .map(|current| Metadata::new(prefs, current))
            .unwrap_or_default();
        let playback = current.map_or(MediaPlayback::Stopped, |current| {
            let progress = metadata.duration.map(|duration| {
                let seconds = current.position.clamp(0.0, duration.as_secs_f64());
                MediaPosition(media_time(seconds).unwrap_or_default())
            });
            if current.playing {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            }
        });
        if metadata != self.metadata {
            let fields = metadata.as_media_metadata();
            // Windows rejects all of the metadata when it cannot open the cover.
            if media.set_metadata(fields.clone()).is_ok()
                || (fields.cover_url.is_some()
                    && media
                        .set_metadata(MediaMetadata {
                            cover_url: None,
                            ..fields
                        })
                        .is_ok())
            {
                self.metadata = metadata;
                // macOS drops the elapsed time together with the old metadata.
                self.playback = None;
            }
        }
        if self.playback.as_ref() != Some(&playback) && media.set_playback(playback.clone()).is_ok()
        {
            self.playback = Some(playback);
        }
    }

    /// Only MPRIS clients can see and change the player's volume.
    pub fn set_volume(&mut self, volume: f64) {
        #[cfg(target_os = "linux")]
        if let Some(media) = &mut self.media {
            let _ = media.set_volume(volume);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = volume;
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        if let Some(controls) = self.media.as_mut() {
            let _ = controls.set_playback(MediaPlayback::Stopped);
        }
    }
}

/// The default clears the previous song. Windows would keep fields that are missing.
#[derive(Default, PartialEq)]
struct Metadata {
    title: String,
    artist: String,
    album: String,
    cover: Option<String>,
    duration: Option<Duration>,
}

impl Metadata {
    fn new(prefs: &Preferences, current: &NowPlaying) -> Self {
        let song = current.song;
        Self {
            title: prefs.title(song).into(),
            artist: prefs.artist(song).into(),
            album: if song.source.is_empty() {
                "OsuMediaPlayer".into()
            } else {
                song.source.clone()
            },
            cover: current.artwork.and_then(cover_url),
            duration: media_time(current.duration).filter(|duration| !duration.is_zero()),
        }
    }

    fn as_media_metadata(&self) -> MediaMetadata<'_> {
        MediaMetadata {
            title: Some(&self.title),
            artist: Some(&self.artist),
            album: Some(&self.album),
            cover_url: self.cover.as_deref(),
            duration: self.duration,
        }
    }
}

fn media_time(seconds: f64) -> Option<Duration> {
    // Keep converted platform time values within signed 64-bit range.
    (0.0..=i32::MAX as f64)
        .contains(&seconds)
        .then(|| Duration::from_secs_f64(seconds))
}

fn cover_url(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    {
        // Souvlaki strips the prefix and opens this as a Windows path.
        Some(format!("file://{}", path.to_str()?))
    }
    #[cfg(not(windows))]
    {
        use std::fmt::Write;
        let mut url = String::from("file://");
        for &byte in path.as_os_str().as_encoded_bytes() {
            if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
                url.push(char::from(byte));
            } else {
                let _ = write!(url, "%{byte:02X}");
            }
        }
        Some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn mpris_reports_each_change_once_and_shuts_down_with_pending_updates() -> anyhow::Result<()> {
        use std::{
            io::{BufRead, BufReader, ErrorKind},
            process::{Command, Stdio},
            time::Instant,
        };

        // Keep test metadata and transport events off the user's session bus.
        const NAME: &str =
            "services::tests::mpris_reports_each_change_once_and_shuts_down_with_pending_updates";
        let mut private_bus = Command::new("dbus-run-session");
        private_bus.arg("--").arg(std::env::current_exe()?);
        match crate::linux::tests::rerun(NAME, &mut private_bus) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                eprintln!("Skipping MPRIS integration test without dbus-run-session");
                return Ok(());
            }
            child => {
                if !child? {
                    return Ok(());
                }
            }
        }

        // The time limit ends the output below if an expected change never arrives.
        let mut monitor = Command::new("timeout")
            .args(["10", "dbus-monitor", "--session"])
            .arg("type='signal',path='/org/mpris/MediaPlayer2'")
            .stdout(Stdio::piped())
            .spawn()?;
        let mut signals = BufReader::new(monitor.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok);
        assert!(
            signals.any(|line| line.ends_with("member=NameLost")),
            "dbus-monitor did not start"
        );

        let (tx, rx) = async_channel::bounded(1);
        let mut services = Services::new(None, tx);
        let start = Instant::now();
        loop {
            let reply = Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--reply-timeout=500",
                    "--dest=org.mpris.MediaPlayer2.OsuMediaPlayer",
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player.PlayPause",
                ])
                .output()?;
            if reply.status.success() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "MPRIS registration failed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(matches!(rx.try_recv(), Ok(MediaControlEvent::Toggle)));

        let song = Song {
            title: "Title".into(),
            title_unicode: Some("曲".into()),
            ..Song::default()
        };
        let mut prefs = Preferences {
            discord: false,
            ..Preferences::default()
        };
        for title_unicode in [false, false, true] {
            prefs.title_unicode = title_unicode;
            services.update(
                &prefs,
                Some(NowPlaying {
                    song: &song,
                    artwork: None,
                    position: 42.0,
                    duration: 60.0,
                    playing: false,
                }),
            );
        }
        services.set_volume(0.25);
        let expected = [
            r#"string "Metadata""#,
            r#"variant string "Title""#,
            r#"string "PlaybackStatus""#,
            // The repeated update changes nothing. New metadata brings the position along.
            r#"string "Metadata""#,
            r#"variant string "曲""#,
            r#"string "PlaybackStatus""#,
            r#"string "Volume""#,
            "variant double 0.25",
        ];
        let changes: Vec<_> = signals
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| expected.contains(&line.as_str()))
            .take(expected.len())
            .collect();
        assert_eq!(changes, expected);
        monitor.kill()?;

        let controls = services.media.as_mut().expect("MPRIS service");
        for seconds in 0..4 {
            controls.set_playback(MediaPlayback::Playing {
                progress: Some(MediaPosition(Duration::from_secs(seconds))),
            })?;
        }
        let start = Instant::now();
        drop(services);
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "slow MPRIS shutdown: {:?}",
            start.elapsed()
        );
        Ok(())
    }

    #[test]
    fn validates_media_seconds() {
        assert_eq!(media_time(1.25), Some(Duration::from_millis(1250)));
        for seconds in [-1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(media_time(seconds), None);
        }
    }

    #[test]
    #[cfg(unix)]
    fn encodes_absolute_artwork_paths() {
        assert_eq!(
            cover_url(Path::new("/a #?/音.png")).as_deref(),
            Some("file:///a%20%23%3F/%E9%9F%B3.png"),
        );
        assert_eq!(cover_url(Path::new("cover.png")), None);
    }
}
