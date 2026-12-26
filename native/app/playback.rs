//! Moves between songs and mirrors the playback engine's state.
use super::*;
use crate::services::NowPlaying;
use souvlaki::{MediaControlEvent as Media, SeekDirection};

impl Music {
    pub(super) fn send(&self, cmd: Command) {
        if let Some(e) = &self.engine {
            e.send(cmd);
        }
    }
    pub(super) fn apply_volume(&mut self) {
        let volume = if self.prefs.muted {
            0.
        } else {
            self.prefs.volume
        };
        self.send(Command::Volume(volume));
        if let Some(services) = &mut self.services {
            services.set_volume(volume);
        }
    }
    pub(super) fn stop(&mut self, cx: &mut Cx) {
        self.generation += 1;
        self.send(Command::Stop);
        self.started = false;
        self.playing = false;
        self.position = 0.;
        self.clear_video(cx);
        self.spectrum.clear();
        self.waveform.clear();
        self.sync_services();
    }
    pub(super) fn clear_video(&mut self, cx: &mut Cx) {
        if let Some(old) = self.video.take() {
            cx.drop_image(old, None);
        }
    }
    pub(super) fn play(&mut self, at: usize, cx: &mut Cx) {
        if let Some(&index) = self.order.get(at) {
            self.queue.select(self.order.clone(), at);
            self.start(index, 0., false, cx);
        }
    }
    pub(super) fn update_video(&mut self, cx: &mut Cx) {
        self.clear_video(cx);
        let Some(i) = self.current else { return };
        let song = &self.songs[i];
        let path = song
            .video_hash
            .as_deref()
            .filter(|_| self.prefs.videos)
            .and_then(|hash| media_path(&self.root, hash));
        if self.started {
            self.send(Command::Video {
                path,
                offset: song.video_offset,
            });
        } else if path.is_some() {
            self.start(i, self.position, true, cx);
        }
    }

    pub(super) fn start(&mut self, index: usize, position: f64, paused: bool, cx: &mut Cx) {
        let Some(song) = self.songs.get(index) else {
            return;
        };
        let Some(audio) = media_path(&self.root, &song.audio_hash) else {
            self.error = Some("Invalid audio hash".into());
            return;
        };
        let video = song
            .video_hash
            .as_deref()
            .filter(|_| self.prefs.videos)
            .and_then(|v| media_path(&self.root, v));
        let changed = self.current != Some(index);
        self.error = None;
        self.generation += 1;
        self.current = Some(index);
        self.position = position;
        self.duration = song.duration;
        self.playing = !paused;
        self.started = true;
        self.prefs.last = Some(song.id.clone());
        self.send(Command::Load {
            generation: self.generation,
            audio,
            video,
            offset: song.video_offset,
            start: position,
            paused,
        });
        self.clear_video(cx);
        if changed {
            self.reload_art(cx);
            self.load_debug(cx);
            self.debug.timestamps.clear();
            self.visualizer = Default::default();
        }
        self.selected = self.order.iter().position(|i| *i == index);
        if let Some(at) = self.selected {
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        self.sync_services();
        self.changed(cx);
    }
    pub(super) fn toggle(&mut self, cx: &mut Cx) {
        if !self.started || (self.duration > 0. && self.position >= self.duration) {
            if let Some(i) = self.current {
                self.start(i, if self.started { 0. } else { self.position }, false, cx);
            } else {
                self.play(0, cx);
            }
        } else {
            self.playing = !self.playing;
            self.send(Command::Pause(!self.playing));
            self.sync_services();
            cx.notify();
        }
    }
    pub(super) fn seek(&mut self, time: f64) {
        self.position = time.clamp(0., self.duration.max(0.));
        if self.started {
            self.send(Command::Seek(self.position));
        }
        self.sync_services();
    }
    pub(super) fn step(&mut self, back: bool, ended: bool, cx: &mut Cx) {
        if back && self.position > 3. {
            self.seek(0.);
        } else if let Some(i) = self
            .queue
            .step(back, self.prefs.shuffle, self.prefs.repeat, ended)
        {
            self.start(i, 0., false, cx);
        } else if ended {
            self.playing = false;
            self.sync_services();
        } else if back {
            self.seek(0.);
        }
        cx.notify();
    }
    pub(super) fn sync_services(&mut self) {
        if let Some(services) = &mut self.services {
            let song = self.current.and_then(|i| self.songs.get(i));
            let artwork = song.and_then(|s| media_path(&self.root, s.background_hash.as_deref()?));
            services.update(
                &self.prefs,
                song.map(|song| NowPlaying {
                    song,
                    artwork: artwork.as_deref(),
                    position: self.position,
                    duration: self.duration,
                    playing: self.playing,
                }),
            );
        }
        self.last_sync = Instant::now();
    }
    pub(super) fn media(&mut self, event: Media, cx: &mut Cx) {
        match event {
            Media::Next => self.step(false, false, cx),
            Media::Previous => self.step(true, false, cx),
            Media::Toggle => self.toggle(cx),
            Media::Play if !self.playing => self.toggle(cx),
            Media::Pause if self.playing => self.toggle(cx),
            Media::Stop => self.stop(cx),
            Media::SetPosition(pos) => self.seek(pos.0.as_secs_f64()),
            Media::SeekBy(dir, delta) => self.seek(
                self.position
                    + if dir == SeekDirection::Forward {
                        delta.as_secs_f64()
                    } else {
                        -delta.as_secs_f64()
                    },
            ),
            Media::Seek(dir) => self.seek(
                self.position
                    + if dir == SeekDirection::Forward {
                        10.
                    } else {
                        -10.
                    },
            ),
            Media::SetVolume(v) if v.is_finite() => {
                self.prefs.volume = v.clamp(0., 1.);
                self.prefs.muted = false;
                self.apply_volume();
                self.changed(cx);
            }
            Media::Raise => cx.activate(true),
            Media::Quit => cx.quit(),
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn update_playback(&mut self, update: engine::Update, cx: &mut Cx) {
        if update.generation != self.generation {
            return;
        }
        let state = update.state;
        self.position = state.position;
        if state.duration > 0. {
            self.duration = state.duration;
        }
        if let Some(error) = state.error {
            let fatal = !error.starts_with("Video ") && !error.starts_with("Audio analysis:");
            self.error = Some(error);
            if fatal && state.paused {
                self.started = false;
                self.playing = false;
                self.sync_services();
            }
        }
        if !self.prefs.videos || !update.visible {
            self.clear_video(cx);
        } else if let Some(frame) = update.frame
            && !self
                .video
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &frame))
        {
            self.clear_video(cx);
            self.video = Some(frame);
        }
        self.spectrum = update.spectrum;
        self.waveform = update.waveform;
        if state.ended {
            self.step(false, true, cx);
        }
        if self.last_sync.elapsed() >= Duration::from_secs(1) {
            self.sync_services();
        }
        cx.notify();
    }
}
