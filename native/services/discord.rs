use std::{
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_channel::{Receiver, Sender};
use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, Timestamps},
};

use super::NowPlaying;
use crate::prefs::Preferences;

const APPLICATION_ID: &str = "1553859353101213770";
const RETRY_DELAY: Duration = Duration::from_secs(15);
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);
// Discord limits how often an activity may change, and a held arrow key seeks many times
// a second. This is just under the player's own interval, so its next update gets through.
const MIN_INTERVAL: Duration = Duration::from_millis(900);

#[derive(Default)]
pub(super) struct Presence {
    worker: Option<Sender<Option<Playback>>>,
}

impl Presence {
    pub(super) fn update(&mut self, playback: Option<Playback>) {
        if self.worker.is_none() && playback.is_some() {
            // Discord can block the worker, which then only needs the latest state.
            let (sender, updates) = async_channel::bounded(1);
            self.worker = thread::Builder::new()
                .name("discord-presence".into())
                .spawn(move || run(updates))
                .is_ok()
                .then_some(sender);
        }
        if let Some(worker) = &self.worker {
            let _ = worker.force_send(playback);
        }
    }
}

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
    pub(super) fn new(prefs: &Preferences, current: &NowPlaying) -> Option<Self> {
        let &NowPlaying {
            song,
            position,
            duration,
            ..
        } = current;
        if !(0.0..=86_400.0).contains(&duration) || !position.is_finite() || position < 0.0 {
            return None;
        }
        let unicode = prefs.discord_unicode.as_str();
        let enabled = |setting| unicode == "on" || (unicode == "app" && setting);
        Some(Self {
            song_id: song.id.clone(),
            title: activity_text(
                localized(
                    &song.title,
                    song.title_unicode.as_deref(),
                    enabled(prefs.title_unicode),
                ),
                "Unknown title",
            ),
            artist: activity_text(
                localized(
                    &song.artist,
                    song.artist_unicode.as_deref(),
                    enabled(prefs.artist_unicode),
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

    fn differs(&self, previous: &Self, now: Instant) -> bool {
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

fn localized<'a>(plain: &'a str, unicode: Option<&'a str>, enabled: bool) -> &'a str {
    unicode
        .filter(|value| enabled && !value.is_empty())
        .unwrap_or(plain)
}

fn activity_text(value: &str, fallback: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return fallback.into();
    }
    let mut units = 0;
    let mut text: String = value
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 128
        })
        .collect();
    // Discord rejects an activity with a title or artist of one character, so follow it
    // with a zero-width space, as osu! does. Ordinary spaces don't count.
    if text.chars().count() == 1 {
        text.push('\u{200b}');
    }
    text
}

/// How the last contact with Discord went, which decides when the next one is due.
enum Contact {
    Cleared,
    Sent(Playback, Instant),
    Failed(Instant),
}

impl Contact {
    /// The player keeps repeating its state, so one that comes too early is not lost.
    fn is_due(&self, desired: &Playback, now: Instant) -> bool {
        match self {
            Self::Cleared => true,
            Self::Sent(previous, at) => {
                let age = now.saturating_duration_since(*at);
                age >= REFRESH_INTERVAL || (age >= MIN_INTERVAL && desired.differs(previous, now))
            }
            Self::Failed(at) => now.saturating_duration_since(*at) >= RETRY_DELAY,
        }
    }
}

fn run(updates: Receiver<Option<Playback>>) {
    let mut client = None;
    let mut last = Contact::Cleared;
    while let Ok(mut desired) = updates.recv_blocking()
        && !updates.is_closed()
    {
        if let Some(playback) = &desired {
            if !last.is_due(playback, Instant::now()) {
                continue;
            }
            if client.is_none() {
                client = connect();
                // The handshake may have blocked while the player changed state.
                desired = updates.try_recv().unwrap_or(desired);
                if updates.is_closed() {
                    break;
                }
            }
        }
        let Some(playback) = desired else {
            disconnect(&mut client);
            last = Contact::Cleared;
            continue;
        };
        last = if client
            .as_mut()
            .is_some_and(|client| show(client, &playback))
        {
            Contact::Sent(playback, Instant::now())
        } else {
            disconnect(&mut client);
            Contact::Failed(Instant::now())
        };
    }
    disconnect(&mut client);
}

fn connect() -> Option<DiscordIpcClient> {
    let mut client = DiscordIpcClient::new(APPLICATION_ID);
    client.connect().is_ok().then_some(client)
}

/// Returns whether Discord accepted the activity.
fn show(client: &mut DiscordIpcClient, playback: &Playback) -> bool {
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    client
        .set_activity(playback.activity(Instant::now(), unix_ms))
        .is_ok()
        && client.recv().is_ok_and(|(opcode, reply)| {
            opcode == 1 && reply["cmd"] == "SET_ACTIVITY" && reply["evt"] != "ERROR"
        })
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
    use crate::model::Song;
    use serde_json::{Value, json};

    fn playback(song: &Song, position: f64, duration: f64) -> Option<Playback> {
        let prefs = Preferences {
            title_unicode: true,
            ..Preferences::default()
        };
        let current = NowPlaying {
            song,
            artwork: None,
            position,
            duration,
            playing: true,
        };
        Playback::new(&prefs, &current)
    }

    #[test]
    fn activity_includes_song_fields_and_timestamps() {
        let song = Song {
            title: "Title".into(),
            title_unicode: Some("曲名".into()),
            artist: "Artist".into(),
            artist_unicode: Some("作者".into()),
            online_id: Some(42),
            ..Song::default()
        };
        let playing = playback(&song, 2.0, 10.0).unwrap();
        let json = serde_json::to_value(
            playing.activity(playing.sampled + Duration::from_secs(1), 10_000),
        )
        .unwrap();
        assert_eq!(json["type"], 2);
        assert_eq!(json["details"], "曲名");
        assert_eq!(json["state"], "Artist");
        assert_eq!(json["timestamps"], json!({"start": 7000, "end": 17000}));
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
    fn handles_unknown_duration_and_truncates_at_unicode_boundaries() {
        let song = Song {
            title: format!("{}😀", "a".repeat(127)),
            ..Song::default()
        };
        let playing = playback(&song, 8.0, 0.0).unwrap();
        let json = serde_json::to_value(playing.activity(playing.sampled, 10_000)).unwrap();
        assert_eq!(json["details"], "a".repeat(127));
        assert_eq!(json["state"], "Unknown artist");
        assert_eq!(json["timestamps"], Value::Null);
        assert_eq!(json["buttons"], Value::Null);
        assert!(playback(&song, 0.0, f64::NAN).is_none());
    }

    #[test]
    fn single_characters_reach_the_minimum_length() {
        for (value, expected) in [
            ("曲", "曲\u{200b}"),
            (" I ", "I\u{200b}"),
            ("ok", "ok"),
            ("  ", "Unknown title"),
            ("", "Unknown title"),
        ] {
            assert_eq!(activity_text(value, "Unknown title"), expected);
        }
    }

    #[test]
    fn contacts_discord_for_changes_at_a_limited_rate() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs_f64(seconds);
        let sample = |id: &str, position, seconds| {
            let song = Song {
                id: id.into(),
                ..Song::default()
            };
            let mut playback = playback(&song, position, 300.0).unwrap();
            playback.sampled = at(seconds);
            playback
        };
        let sent = Contact::Sent(sample("a", 2.0, 0.0), start);
        // Ordinary progress only repeats the activity in case Discord has restarted.
        assert!(!sent.is_due(&sample("a", 3.0, 1.0), at(1.0)));
        assert!(sent.is_due(&sample("a", 62.0, 60.0), at(60.0)));
        // A held key seeks or skips many times before the player's next regular update.
        for (id, position) in [("a", 17.0), ("b", 0.0)] {
            assert!(!sent.is_due(&sample(id, position, 0.1), at(0.1)));
            assert!(sent.is_due(&sample(id, position, 1.0), at(1.0)));
        }
        let failed = Contact::Failed(start);
        assert!(!failed.is_due(&sample("b", 0.0, 14.0), at(14.0)));
        assert!(failed.is_due(&sample("b", 1.0, 15.0), at(15.0)));
        assert!(Contact::Cleared.is_due(&sample("a", 2.0, 0.0), start));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn worker_sends_the_latest_state_and_clears_it() -> anyhow::Result<()> {
        use std::{
            io::{Read, Write},
            os::unix::net::{UnixListener, UnixStream},
            process::Command,
        };

        // A private runtime directory keeps the test away from the user's Discord.
        const NAME: &str = "services::discord::tests::worker_sends_the_latest_state_and_clears_it";
        let directory = tempfile::tempdir()?;
        let mut command = Command::new(std::env::current_exe()?);
        command.env("XDG_RUNTIME_DIR", directory.path());
        if !crate::linux::tests::rerun(NAME, &mut command)? {
            return Ok(());
        }

        fn receive(socket: &mut UnixStream) -> anyhow::Result<(u32, Value)> {
            let (mut opcode, mut length) = ([0; 4], [0; 4]);
            socket.read_exact(&mut opcode)?;
            socket.read_exact(&mut length)?;
            let mut body = vec![0; u32::from_le_bytes(length) as usize];
            socket.read_exact(&mut body)?;
            Ok((u32::from_le_bytes(opcode), serde_json::from_slice(&body)?))
        }
        fn reply(socket: &mut UnixStream, value: Value) -> std::io::Result<()> {
            let body = value.to_string();
            socket.write_all(&1_u32.to_le_bytes())?;
            socket.write_all(&(body.len() as u32).to_le_bytes())?;
            socket.write_all(body.as_bytes())
        }
        let song = |title: &str| {
            let song = Song {
                title: title.into(),
                ..Song::default()
            };
            playback(&song, 0.0, 60.0)
        };
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap();
        let discord = UnixListener::bind(std::path::Path::new(&runtime).join("discord-ipc-0"))?;
        let mut presence = Presence::default();
        for shutdown in [false, true] {
            presence.update(song("First"));
            let mut socket = discord.accept()?.0;
            socket.set_read_timeout(Some(Duration::from_secs(5)))?;
            let (opcode, hello) = receive(&mut socket)?;
            assert_eq!((opcode, &hello["client_id"]), (0, &APPLICATION_ID.into()));
            // The song changes before Discord answers the handshake.
            presence.update(song("Second"));
            presence.update(song("Third"));
            reply(&mut socket, json!({"cmd": "DISPATCH", "evt": "READY"}))?;
            let (_, shown) = receive(&mut socket)?;
            assert_eq!(shown["args"]["activity"]["details"], "Third");
            reply(&mut socket, json!({"cmd": "SET_ACTIVITY", "evt": null}))?;
            if shutdown {
                presence = Presence::default();
            } else {
                presence.update(None);
            }
            let (_, cleared) = receive(&mut socket)?;
            assert_eq!(cleared["args"]["activity"], Value::Null);
            assert_eq!(receive(&mut socket)?.0, 2);
            assert!(receive(&mut socket).is_err());
        }
        drop(presence);
        Ok(())
    }
}
