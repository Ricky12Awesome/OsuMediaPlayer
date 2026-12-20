use crate::{
    artwork,
    player::{Player, Snapshot},
};
use gpui::RenderImage;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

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
    width: u32,
    height: u32,
    cover: bool,
    blur: f32,
    style: String,
    direction: String,
    fft_size: usize,
}

#[derive(Default)]
struct Pending {
    transport: Option<Command>,
    video: Option<(Option<PathBuf>, f64)>,
    pause: Option<bool>,
    seek: Option<f64>,
    volume: Option<f64>,
    view: Option<View>,
    closed: bool,
}

pub struct Engine {
    pending: Arc<Mutex<Pending>>,
    worker: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn send(&self, command: Command) {
        let mut pending = self.pending.lock().unwrap();
        match command {
            Command::Load { .. } | Command::Stop => {
                pending.transport = Some(command);
                pending.video = None;
                pending.pause = None;
                pending.seek = None;
            }
            Command::Video { path, offset } => {
                if let Some(Command::Load {
                    video, offset: old, ..
                }) = &mut pending.transport
                {
                    *video = path;
                    *old = offset;
                } else {
                    pending.video = Some((path, offset));
                }
            }
            Command::Pause(paused) => pending.pause = Some(paused),
            Command::Seek(seconds) if seconds.is_finite() => pending.seek = Some(seconds),
            Command::Volume(volume) if volume.is_finite() => pending.volume = Some(volume),
            Command::Seek(_) | Command::Volume(_) => return,
            Command::View {
                width,
                height,
                cover,
                blur,
                style,
                direction,
                fft_size,
            } => {
                pending.view = Some(View {
                    width,
                    height,
                    cover,
                    blur: if blur.is_finite() { blur } else { 0.0 },
                    style,
                    direction,
                    fft_size,
                });
            }
        }
        drop(pending);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed = true;
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

pub fn start(muted: bool) -> (Engine, async_channel::Receiver<Update>) {
    let pending = Arc::new(Mutex::new(Pending::default()));
    let inbox = pending.clone();
    let (sender, receiver) = async_channel::bounded(1);
    let drain = receiver.clone();
    let worker = thread::spawn(move || run(muted, inbox, sender, drain));
    (
        Engine {
            pending,
            worker: Some(worker),
        },
        receiver,
    )
}

fn run(
    muted: bool,
    inbox: Arc<Mutex<Pending>>,
    sender: async_channel::Sender<Update>,
    drain: async_channel::Receiver<Update>,
) {
    let mut player = Player::new(muted).map_err(|error| format!("{error:#}"));
    let mut generation = 0;
    let mut active = false;
    let mut view = View::default();
    let mut raw_frame = None;
    let mut frame = None;
    let mut previous = None;
    let mut last_tick = None::<Instant>;
    let mut idle = true;

    loop {
        let pending = std::mem::take(&mut *inbox.lock().unwrap());
        if pending.closed || sender.is_closed() || sender.receiver_count() == 1 {
            return;
        }
        let changed = pending.transport.is_some()
            || pending.video.is_some()
            || pending.seek.is_some()
            || pending.pause.is_some()
            || pending.volume.is_some()
            || pending.view.is_some();
        let interval = Duration::from_millis(if idle { 4 } else { 16 });
        if !changed {
            let remaining = last_tick.map_or(Duration::ZERO, |tick| {
                interval.saturating_sub(tick.elapsed())
            });
            if !remaining.is_zero() {
                thread::park_timeout(remaining);
                continue;
            }
        }
        last_tick = Some(Instant::now());

        let view_changed = if let Some(next) = pending.view {
            let changed = next != view;
            view = next;
            changed
        } else {
            false
        };
        if pending.transport.is_some() {
            raw_frame = None;
            frame = None;
            previous = None;
            let _ = drain.try_recv();
        }

        let mut state = Snapshot {
            paused: true,
            ..Snapshot::default()
        };
        let mut visible = false;
        let mut spectrum = Vec::new();
        let mut waveform = Vec::new();
        match &mut player {
            Ok(player) => {
                if let Some(volume) = pending.volume {
                    player.set_volume(volume);
                }
                match pending.transport {
                    Some(Command::Load {
                        generation: next,
                        audio,
                        video,
                        offset,
                        start,
                        paused,
                    }) => {
                        generation = next;
                        let result = player.load_paused(
                            &audio,
                            video.as_deref(),
                            offset,
                            pending.seek.unwrap_or(start),
                            pending.pause.unwrap_or(paused),
                        );
                        active = result.is_ok();
                        state.error = result.err().map(|error| format!("{error:#}"));
                    }
                    Some(Command::Stop) => {
                        player.stop();
                        active = false;
                    }
                    _ => {
                        if let Some(seek) = pending.seek {
                            player.seek(seek);
                        }
                        if let Some(paused) = pending.pause {
                            player.set_paused(paused);
                        }
                    }
                }
                if view_changed && view.fft_size == 0 {
                    player.clear_analysis();
                }
                if active {
                    if let Some((path, offset)) = pending.video {
                        raw_frame = None;
                        frame = None;
                        player.set_video(path.as_deref(), offset);
                    }
                    state = player.tick();
                    let rendered = player.frame_with_fit(view.width, view.height, view.cover);
                    visible = view.width != 0 && view.height != 0 && player.video_visible();
                    if !visible {
                        raw_frame = None;
                        frame = None;
                    } else if rendered.is_some() || view_changed {
                        if let Some(rendered) = rendered {
                            raw_frame = Some(rendered);
                        }
                        frame = raw_frame.as_ref().map(|image| {
                            artwork::blur_frame(image, view.blur, &view.style, &view.direction)
                                .unwrap_or_else(|| image.clone())
                        });
                    }
                    if view.fft_size > 0 && !state.paused {
                        (spectrum, waveform) = player.signals(view.fft_size);
                    }
                }
            }
            Err(error) => {
                if let Some(Command::Load {
                    generation: next, ..
                }) = pending.transport
                {
                    generation = next;
                }
                if previous.is_none() {
                    state.error = Some(error.clone());
                }
            }
        }

        idle = !active || state.paused;
        let frame_id = frame.as_ref().map(|image| Arc::as_ptr(image) as usize);
        let mut steady_state = state.clone();
        steady_state.ended = false;
        steady_state.error = None;
        let current = (steady_state, visible, frame_id);
        if changed
            || !idle
            || state.ended
            || state.error.is_some()
            || previous.as_ref() != Some(&current)
        {
            previous = Some(current);
            publish(
                &sender,
                &drain,
                Update {
                    generation,
                    state,
                    visible,
                    frame: frame.clone(),
                    spectrum,
                    waveform,
                },
            );
        }
        if idle {
            // Commands and libmpv callbacks wake us immediately for seeks and paused previews.
            thread::park_timeout(Duration::from_secs(1));
        }
    }
}

fn publish(
    sender: &async_channel::Sender<Update>,
    drain: &async_channel::Receiver<Update>,
    update: Update,
) {
    if let Err(async_channel::TrySendError::Full(mut update)) = sender.try_send(update) {
        if let Ok(old) = drain.try_recv() {
            // Keep one-shot events when the UI has yet to consume them.
            update.state.ended |= old.state.ended;
            update.state.error = update.state.error.or(old.state.error);
        }
        let _ = sender.try_send(update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_update_keeps_unread_end_event() {
        let (tx, rx) = async_channel::bounded(1);
        for position in [1.0, 2.0, 3.0] {
            publish(
                &tx,
                &rx,
                Update {
                    generation: 1,
                    state: Snapshot {
                        position,
                        ended: position == 1.0,
                        ..Snapshot::default()
                    },
                    visible: false,
                    frame: None,
                    spectrum: Vec::new(),
                    waveform: Vec::new(),
                },
            );
        }
        let update = rx.try_recv().unwrap();
        assert_eq!(update.state.position, 3.0);
        assert!(update.state.ended);
        assert!(rx.is_empty());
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
