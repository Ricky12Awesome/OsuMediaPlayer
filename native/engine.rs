use crate::player::{Player, Snapshot, VideoView};
use gpui::{ImageId, RenderImage};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(PartialEq)]
pub enum Command {
    Load {
        generation: u64,
        audio: PathBuf,
        video: Option<PathBuf>,
        offset: f64,
        start: f64,
        paused: bool,
    },
    Video {
        path: Option<PathBuf>,
        offset: f64,
    },
    Pause(bool),
    Stop,
    Seek(f64),
    Volume(f64),
    View {
        width: u32,
        height: u32,
        cover: bool,
        blur: f32,
        style: String,
        direction: String,
        fft_size: usize,
    },
}

pub struct Update {
    pub generation: u64,
    pub state: Snapshot,
    pub visible: bool,
    pub frame: Option<Arc<RenderImage>>,
    pub spectrum: Vec<f32>,
    pub waveform: Vec<f32>,
}

#[derive(Default, PartialEq)]
struct View {
    video: Arc<VideoView>,
    fft_size: usize,
}

/// What the worker has yet to do. Only the newest command of each kind counts.
#[derive(Default, PartialEq)]
struct Pending {
    transport: Option<Command>,
    video: Option<(Option<PathBuf>, f64)>,
    pause: Option<bool>,
    seek: Option<f64>,
    volume: Option<f64>,
    view: Option<View>,
    closed: bool,
}

impl Pending {
    fn push(&mut self, command: Command) {
        // Commands that follow a load the worker hasn't started yet become part of it.
        match (command, &mut self.transport) {
            (command @ (Command::Load { .. } | Command::Stop), transport) => {
                *transport = Some(command);
                self.video = None;
                self.pause = None;
                self.seek = None;
            }
            (Command::Seek(seconds), _) if !seconds.is_finite() => {}
            (Command::Volume(volume), _) if !volume.is_finite() => {}
            (
                Command::Video { path, offset },
                Some(Command::Load {
                    video, offset: old, ..
                }),
            ) => {
                *video = path;
                *old = offset;
            }
            (Command::Pause(pause), Some(Command::Load { paused, .. })) => *paused = pause,
            (Command::Seek(seconds), Some(Command::Load { start, .. })) => *start = seconds,
            (Command::Video { path, offset }, _) => self.video = Some((path, offset)),
            (Command::Pause(paused), _) => self.pause = Some(paused),
            (Command::Seek(seconds), _) => self.seek = Some(seconds),
            (Command::Volume(volume), _) => self.volume = Some(volume),
            (
                Command::View {
                    width,
                    height,
                    cover,
                    blur,
                    style,
                    direction,
                    fft_size,
                },
                _,
            ) => {
                self.view = Some(View {
                    video: Arc::new(VideoView {
                        width,
                        height,
                        cover,
                        blur: if blur.is_finite() { blur } else { 0.0 },
                        style,
                        direction,
                    }),
                    fft_size,
                });
            }
        }
    }
}

/// Every change leaves the mailbox valid, so a panic elsewhere must not spread to the UI thread.
fn lock(mailbox: &Mutex<Pending>) -> MutexGuard<'_, Pending> {
    mailbox.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Engine {
    mailbox: Arc<Mutex<Pending>>,
    worker: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn send(&self, command: Command) {
        lock(&self.mailbox).push(command);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        lock(&self.mailbox).closed = true;
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

pub fn start(muted: bool) -> (Engine, async_channel::Receiver<Update>) {
    let mailbox = Arc::new(Mutex::new(Pending::default()));
    let inbox = mailbox.clone();
    let (sender, receiver) = async_channel::bounded(1);
    let outbox = Outbox {
        sender,
        unread: receiver.clone(),
        last: None,
    };
    let worker = thread::spawn(move || run(muted, &inbox, outbox));
    (
        Engine {
            mailbox,
            worker: Some(worker),
        },
        receiver,
    )
}

fn run(muted: bool, inbox: &Mutex<Pending>, mut outbox: Outbox) {
    let mut worker = Worker::new(muted);
    let mut due = Instant::now();
    while let Some(pending) = next(inbox, &outbox, due) {
        let tick = Instant::now();
        let commanded = pending != Pending::default();
        if pending.transport.is_some() {
            outbox.discard_unread();
        }
        worker.apply(pending);
        let update = worker.update();
        let playing = !update.state.paused;
        outbox.publish(update, commanded || playing);
        due = tick + Duration::from_millis(if playing { 16 } else { 4 });
        if !playing {
            // Commands and libmpv callbacks wake us immediately for seeks and paused previews.
            thread::park_timeout(Duration::from_secs(1));
        }
    }
}

/// Waits for commands or the next tick, whichever comes first. Returns None once nobody listens.
fn next(inbox: &Mutex<Pending>, outbox: &Outbox, due: Instant) -> Option<Pending> {
    loop {
        let pending = std::mem::take(&mut *lock(inbox));
        if pending.closed || outbox.abandoned() {
            return None;
        }
        let remaining = due.saturating_duration_since(Instant::now());
        if remaining.is_zero() || pending != Pending::default() {
            return Some(pending);
        }
        thread::park_timeout(remaining);
    }
}

/// The player and what the window last asked to see of it.
struct Worker {
    player: Player,
    generation: u64,
    view: View,
    frame: Option<Arc<RenderImage>>,
}

impl Worker {
    fn new(muted: bool) -> Self {
        Self {
            player: Player::new(muted),
            generation: 0,
            view: View::default(),
            frame: None,
        }
    }

    fn apply(&mut self, pending: Pending) {
        let player = &mut self.player;
        if let Some(volume) = pending.volume {
            player.set_volume(volume);
        }
        if let Some(view) = pending.view {
            if view.fft_size == 0 {
                player.clear_analysis();
            }
            self.view = view;
        }
        if pending.transport.is_some() || pending.video.is_some() {
            self.frame = None;
        }
        match pending.transport {
            Some(Command::Load {
                generation,
                audio,
                video,
                offset,
                start,
                paused,
            }) => {
                self.generation = generation;
                player.load(&audio, video.as_deref(), offset, start, paused);
            }
            Some(Command::Stop) => player.stop(),
            _ => {}
        }
        if let Some(seconds) = pending.seek {
            player.seek(seconds);
        }
        if let Some(paused) = pending.pause {
            player.set_paused(paused);
        }
        if let Some((path, offset)) = pending.video {
            player.set_video(path.as_deref(), offset);
        }
    }

    fn update(&mut self) -> Update {
        let state = self.player.tick();
        let view = &self.view.video;
        let rendered = self.player.video_frame(view);
        let visible = view.width != 0 && view.height != 0 && self.player.video_visible();
        if !visible {
            self.frame = None;
        } else if rendered.is_some() {
            self.frame = rendered;
        }
        let (spectrum, waveform) = if self.view.fft_size > 0 && !state.paused {
            self.player.signals(self.view.fft_size)
        } else {
            Default::default()
        };
        Update {
            generation: self.generation,
            state,
            visible,
            frame: self.frame.clone(),
            spectrum,
            waveform,
        }
    }
}

/// Holds at most the newest update, so a busy window never falls behind.
struct Outbox {
    sender: async_channel::Sender<Update>,
    unread: async_channel::Receiver<Update>,
    // What the window shows, to stay silent while nothing changes.
    last: Option<(Snapshot, bool, Option<ImageId>)>,
}

impl Outbox {
    fn abandoned(&self) -> bool {
        // One receiver is our own.
        self.sender.is_closed() || self.sender.receiver_count() == 1
    }

    /// An update about the previous song must not end or fail the next one.
    fn discard_unread(&self) {
        let _ = self.unread.try_recv();
    }

    fn publish(&mut self, update: Update, always: bool) {
        let event = update.state.ended || update.state.error.is_some();
        let steady = Snapshot {
            ended: false,
            error: None,
            ..update.state
        };
        let current = (
            steady,
            update.visible,
            update.frame.as_ref().map(|frame| frame.id),
        );
        if !always && !event && self.last.as_ref() == Some(&current) {
            return;
        }
        self.last = Some(current);
        if let Err(async_channel::TrySendError::Full(mut update)) = self.sender.try_send(update) {
            if let Ok(old) = self.unread.try_recv() {
                // Keep one-shot events when the UI has yet to consume them.
                update.state.ended |= old.state.ended;
                let newer = std::mem::replace(&mut update.state.error, old.state.error);
                if let Some(error) = newer {
                    error.report(&mut update.state.error);
                }
            }
            let _ = self.sender.try_send(update);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::PlaybackError;

    fn update(position: f64) -> Update {
        Update {
            generation: 1,
            state: Snapshot {
                position,
                ..Snapshot::default()
            },
            visible: false,
            frame: None,
            spectrum: Vec::new(),
            waveform: Vec::new(),
        }
    }

    fn outbox() -> Outbox {
        let (sender, unread) = async_channel::bounded(1);
        Outbox {
            sender,
            unread,
            last: None,
        }
    }

    #[test]
    fn latest_update_keeps_unread_events() {
        let error = |message: &str, fatal| {
            Some(PlaybackError {
                message: message.into(),
                fatal,
            })
        };
        let mut outbox = outbox();
        let mut first = update(1.0);
        first.state.ended = true;
        first.state.error = error("audio", true);
        let mut second = update(2.0);
        second.state.error = error("video", false);
        for update in [first, second, update(3.0)] {
            outbox.publish(update, true);
        }
        let state = outbox.unread.try_recv().unwrap().state;
        assert_eq!(state.position, 3.0);
        assert!(state.ended);
        assert_eq!(state.error, error("audio", true));
        assert!(outbox.unread.is_empty());
    }

    #[test]
    fn only_changes_and_events_are_published_while_idle() {
        let mut outbox = outbox();
        let mut published = |update| {
            outbox.publish(update, false);
            outbox.unread.try_recv().is_ok()
        };
        assert!(published(update(1.0)));
        assert!(!published(update(1.0)));
        let mut ended = update(1.0);
        ended.state.ended = true;
        assert!(published(ended));
        assert!(!published(update(1.0)));
        assert!(published(update(2.0)));
    }

    fn load(generation: u64) -> Command {
        Command::Load {
            generation,
            audio: "audio".into(),
            video: Some("video".into()),
            offset: 1.0,
            start: 2.0,
            paused: false,
        }
    }

    #[test]
    fn commands_amend_a_load_that_has_not_started() {
        let mut pending = Pending::default();
        pending.push(Command::Seek(50.0));
        pending.push(Command::Volume(0.5));
        pending.push(load(7));
        pending.push(Command::Seek(f64::NAN));
        pending.push(Command::Seek(9.0));
        pending.push(Command::Pause(true));
        pending.push(Command::Video {
            path: None,
            offset: 3.0,
        });
        let expected = Pending {
            transport: Some(Command::Load {
                generation: 7,
                audio: "audio".into(),
                video: None,
                offset: 3.0,
                start: 9.0,
                paused: true,
            }),
            volume: Some(0.5),
            ..Pending::default()
        };
        assert!(pending == expected);
        // Nothing meant for the abandoned song may reach the next one.
        pending.push(Command::Stop);
        pending.push(Command::Pause(false));
        pending.push(load(8));
        assert!(
            pending
                == Pending {
                    transport: Some(load(8)),
                    volume: Some(0.5),
                    ..Pending::default()
                }
        );
    }

    #[test]
    #[ignore = "requires libmpv2"]
    fn synthetic_null_audio_survives_missing_video() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("tone.wav");
        let rate = 44_100_u32;
        let bytes = rate * 3 * 2;
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        for i in 0..rate * 3 {
            let sample = (std::f32::consts::TAU * i as f32 / 32.0).sin() * 16_384.0;
            wav.extend((sample as i16).to_le_bytes());
        }
        std::fs::write(&audio, wav).unwrap();

        let (engine, updates) = start(true);
        engine.send(Command::Volume(0.0));
        engine.send(Command::Load {
            generation: 4,
            audio,
            video: Some(dir.path().join("missing-video")),
            offset: 0.0,
            start: 0.0,
            paused: true,
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let wait = |matches: &dyn Fn(&Update) -> bool| {
            while Instant::now() < deadline {
                if let Ok(update) = updates.try_recv()
                    && update.generation == 4
                    && matches(&update)
                {
                    return update;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("Timed out waiting for playback update");
        };
        let paused = wait(&|update| update.state.error.is_some());
        assert!(paused.state.paused);
        assert!(!paused.visible);
        assert!(paused.spectrum.is_empty());
        engine.send(Command::View {
            width: 0,
            height: 0,
            cover: false,
            blur: 0.0,
            style: String::new(),
            direction: String::new(),
            fft_size: 2048,
        });
        engine.send(Command::Pause(false));
        let playing = wait(&|update| !update.spectrum.is_empty());
        assert!(playing.state.position > 0.0);
        assert!(playing.state.duration >= 3.0);
        assert_eq!(playing.waveform.len(), 2048);
        let (bin, amplitude) = playing
            .spectrum
            .iter()
            .enumerate()
            .max_by(|(_, left), (_, right)| left.total_cmp(right))
            .unwrap();
        assert_eq!(bin, 64);
        assert!((amplitude - 0.5).abs() < 0.05);
        engine.send(Command::Stop);
        wait(&|update| update.state.paused && update.state.duration == 0.0);
        drop(engine);
        while !updates.is_closed() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(updates.is_closed());
    }
}
