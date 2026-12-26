mod discord;

use std::{ffi::c_void, path::Path, time::Duration};

use async_channel::Sender;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};

use crate::{model::Song, prefs::DiscordUnicode};

pub struct Services {
    media: Option<MediaControls>,
    metadata: Option<Metadata>,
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
            metadata: None,
            playback: None,
            discord: discord::Presence::default(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        song: Option<&Song>,
        artwork: Option<&Path>,
        position: f64,
        duration: f64,
        playing: bool,
        title_unicode: bool,
        artist_unicode: bool,
        discord: bool,
        discord_unicode: DiscordUnicode,
    ) {
        self.discord
            .update(song.filter(|_| discord && playing).and_then(|song| {
                discord::Playback::new(
                    song,
                    position,
                    duration,
                    title_unicode,
                    artist_unicode,
                    discord_unicode,
                )
            }));
        let Some(media) = self.media.as_mut() else {
            return;
        };
        let duration = media_time(duration).filter(|duration| !duration.is_zero());
        let playback = if song.is_some() {
            let progress = duration.map(|duration| {
                let seconds = position.clamp(0.0, duration.as_secs_f64());
                MediaPosition(media_time(seconds).unwrap_or_default())
            });
            if playing {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            }
        } else {
            MediaPlayback::Stopped
        };
        let metadata = song.map(|song| Metadata {
            title: localized(&song.title, song.title_unicode.as_deref(), title_unicode).into(),
            artist: localized(&song.artist, song.artist_unicode.as_deref(), artist_unicode).into(),
            album: if song.source.is_empty() {
                "OsuMediaPlayer".into()
            } else {
                song.source.clone()
            },
            cover: artwork.and_then(cover_url),
            duration,
        });
        if metadata != self.metadata {
            let fields = metadata.as_ref().map_or(
                MediaMetadata {
                    title: Some(""),
                    artist: Some(""),
                    album: Some(""),
                    ..MediaMetadata::default()
                },
                Metadata::as_media_metadata,
            );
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
            }
        }
        if self.playback.as_ref() != Some(&playback) && media.set_playback(playback.clone()).is_ok()
        {
            self.playback = Some(playback);
        }
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        if let Some(controls) = self.media.as_mut() {
            let _ = controls.set_playback(MediaPlayback::Stopped);
        }
    }
}

#[derive(PartialEq)]
struct Metadata {
    title: String,
    artist: String,
    album: String,
    cover: Option<String>,
    duration: Option<Duration>,
}

impl Metadata {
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

fn localized<'a>(plain: &'a str, unicode: Option<&'a str>, enabled: bool) -> &'a str {
    unicode
        .filter(|value| enabled && !value.is_empty())
        .unwrap_or(plain)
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
    fn mpris_shutdown_with_pending_updates() -> anyhow::Result<()> {
        use std::{process::Command, time::Instant};

        // Keep test metadata and transport events off the user's session bus.
        const CHILD: &str = "OMP_PRIVATE_MPRIS_TEST";
        if std::env::var_os(CHILD).is_none() {
            let result = Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe()?)
                .args([
                    "--exact",
                    "services::tests::mpris_shutdown_with_pending_updates",
                ])
                .env(CHILD, "1")
                .status();
            if matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                eprintln!("Skipping MPRIS integration test without dbus-run-session");
                return Ok(());
            }
            assert!(result?.success());
            return Ok(());
        }

        let (tx, rx) = async_channel::bounded(1);
        let mut services = Services::new(None, tx);
        let controls = services.media.as_mut().expect("MPRIS service");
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
