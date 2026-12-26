use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_channel::{Receiver, Sender};
use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, Timestamps},
};

use super::localized;
use crate::{model::Song, prefs::DiscordUnicode};

const APPLICATION_ID: &str = "1553859353101213770";
const RETRY_DELAY: Duration = Duration::from_secs(15);
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Presence {
    worker: Option<(Sender<()>, LatestPlayback)>,
}

type LatestPlayback = Arc<Mutex<Option<Playback>>>;

impl Presence {
    pub(super) fn update(&mut self, playback: Option<Playback>) {
        if self.worker.is_none() && playback.is_some() {
            let (wake, receiver) = async_channel::bounded(1);
            let latest = LatestPlayback::default();
            let mailbox = latest.clone();
            if thread::Builder::new()
                .name("discord-presence".into())
                .spawn(move || run(receiver, mailbox))
                .is_ok()
            {
                self.worker = Some((wake, latest));
            }
        }
        if let Some((wake, latest)) = &self.worker {
            *latest.lock().unwrap() = playback;
            let _ = wake.try_send(());
        }
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        if let Some((wake, _)) = &self.worker {
            wake.close();
        }
    }
}

#[derive(Clone)]
pub(super) struct Playback {
    song_id: String,
    title: String,
    artist: String,
    online_id: Option<i64>,
    position: f64,
    duration: f64,
    sampled: Instant,
}

impl Playback {
    pub(super) fn new(
        song: &Song,
        position: f64,
        duration: f64,
        title_unicode: bool,
        artist_unicode: bool,
        unicode: DiscordUnicode,
    ) -> Option<Self> {
        if !(0.0..=86_400.0).contains(&duration) || !position.is_finite() || position < 0.0 {
            return None;
        }
        Some(Self {
            song_id: song.id.clone(),
            title: activity_text(
                localized(
                    &song.title,
                    song.title_unicode.as_deref(),
                    unicode.enabled(title_unicode),
                ),
                "Unknown title",
            ),
            artist: activity_text(
                localized(
                    &song.artist,
                    song.artist_unicode.as_deref(),
                    unicode.enabled(artist_unicode),
                ),
                "Unknown artist",
            ),
            online_id: song
                .online_id
                .filter(|id| (1..=9_007_199_254_740_991).contains(id)),
            position: position.min(duration),
            duration,
            sampled: Instant::now(),
        })
    }

    fn position_at(&self, now: Instant) -> f64 {
        (self.position + now.saturating_duration_since(self.sampled).as_secs_f64())
            .min(self.duration)
    }

    fn needs_refresh(&self, previous: &Self, now: Instant) -> bool {
        self.song_id != previous.song_id
            || self.title != previous.title
            || self.artist != previous.artist
            || self.online_id != previous.online_id
            || self.duration != previous.duration
            || (self.position_at(now) - previous.position_at(now)).abs() >= 0.5
    }

    fn activity(&self, now: Instant, unix_ms: i64) -> Activity<'_> {
        let mut activity = Activity::new()
            .activity_type(ActivityType::Listening)
            .details(self.title.as_str())
            .state(self.artist.as_str());
        if self.duration > 0.0 {
            let elapsed = self.position_at(now);
            activity = activity.timestamps(
                Timestamps::new()
                    .start(unix_ms - (elapsed * 1000.0).round() as i64)
                    .end(unix_ms + ((self.duration - elapsed) * 1000.0).round() as i64),
            );
        }
        if let Some(id) = self.online_id {
            let listing = format!("https://osu.ppy.sh/beatmapsets/{id}");
            activity = activity
                .assets(
                    Assets::new()
                        .large_image(format!("https://b.ppy.sh/thumb/{id}l.jpg"))
                        .large_url(listing.clone()),
                )
                .buttons(vec![Button::new("View beatmap", listing)]);
        }
        activity
    }
}

fn activity_text(value: &str, fallback: &str) -> String {
    let mut units = 0;
    if value.is_empty() {
        return fallback.into();
    }
    value
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 128
        })
        .collect()
}

fn run(wake: Receiver<()>, latest: LatestPlayback) {
    let mut client = None;
    let mut applied: Option<(Playback, Instant)> = None;
    let mut retry_at = None;
    while wake.recv_blocking().is_ok() && !wake.is_closed() {
        let desired = latest.lock().unwrap().clone();
        let Some(desired) = desired else {
            if applied.take().is_some() {
                disconnect(&mut client);
            }
            retry_at = None;
            continue;
        };
        let now = Instant::now();
        if retry_at.is_some_and(|deadline| now < deadline)
            || applied.as_ref().is_some_and(|(previous, sent)| {
                now.duration_since(*sent) < REFRESH_INTERVAL
                    && !desired.needs_refresh(previous, now)
            })
        {
            continue;
        }
        if client.is_none() {
            let mut connection = DiscordIpcClient::new(APPLICATION_ID);
            if connection.connect().is_ok() {
                client = Some(connection);
            }
        }
        if wake.is_closed() {
            break;
        }
        // A handshake may have blocked while the player changed state.
        let desired = latest.lock().unwrap().clone();
        let Some(desired) = desired else {
            disconnect(&mut client);
            applied = None;
            retry_at = None;
            continue;
        };

        let now = Instant::now();
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let success = client.as_mut().is_some_and(|client| {
            client.set_activity(desired.activity(now, unix_ms)).is_ok()
                && client.recv().is_ok_and(|(opcode, reply)| {
                    opcode == 1 && reply["cmd"] == "SET_ACTIVITY" && reply["evt"] != "ERROR"
                })
        });
        if success {
            applied = Some((desired, now));
            retry_at = None;
        } else {
            disconnect(&mut client);
            applied = None;
            retry_at = Some(Instant::now() + RETRY_DELAY);
        }
    }
    disconnect(&mut client);
}

fn disconnect(client: &mut Option<DiscordIpcClient>) {
    if let Some(mut client) = client.take() {
        let _ = client.clear_activity();
        let _ = client.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_includes_song_fields_and_timestamps() {
        let song = Song {
            title: "Title".into(),
            title_unicode: Some("曲".into()),
            artist: "Artist".into(),
            artist_unicode: Some("作者".into()),
            online_id: Some(42),
            ..Song::default()
        };
        let playing = Playback::new(&song, 2.0, 10.0, true, false, DiscordUnicode::App).unwrap();
        let json = serde_json::to_value(
            playing.activity(playing.sampled + Duration::from_secs(1), 10_000),
        )
        .unwrap();
        assert_eq!(json["type"], 2);
        assert_eq!(json["details"], "曲");
        assert_eq!(json["state"], "Artist");
        assert_eq!(
            json["timestamps"],
            serde_json::json!({"start": 7000, "end": 17000})
        );
        assert_eq!(
            json["assets"]["large_image"],
            "https://b.ppy.sh/thumb/42l.jpg"
        );
        assert_eq!(
            json["assets"]["large_url"],
            "https://osu.ppy.sh/beatmapsets/42"
        );
        assert_eq!(json["buttons"][0]["url"], json["assets"]["large_url"]);
    }

    #[test]
    fn treats_ticks_as_progress_and_refreshes_on_seeks() {
        let song = Song::default();
        let previous = Playback::new(&song, 2.0, 30.0, false, false, DiscordUnicode::Off).unwrap();
        let mut next = previous.clone();
        next.sampled += Duration::from_secs(1);
        next.position = 3.0;
        assert!(!next.needs_refresh(&previous, next.sampled));
        next.position = 17.0;
        assert!(next.needs_refresh(&previous, next.sampled));
    }

    #[test]
    fn handles_unknown_duration_and_truncates_at_unicode_boundaries() {
        let song = Song {
            title: format!("{}😀", "a".repeat(127)),
            ..Song::default()
        };
        let playing = Playback::new(&song, 8.0, 0.0, false, false, DiscordUnicode::On).unwrap();
        let json = serde_json::to_value(playing.activity(playing.sampled, 10_000)).unwrap();
        assert_eq!(json["details"], "a".repeat(127));
        assert_eq!(json["state"], "Unknown artist");
        assert_eq!(json["timestamps"], serde_json::Value::Null);
        assert_eq!(json["buttons"], serde_json::Value::Null);
        assert!(Playback::new(&song, 0.0, f64::NAN, false, false, DiscordUnicode::Off).is_none());
    }
}
