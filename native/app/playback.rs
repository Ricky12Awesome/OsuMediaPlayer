//! Moves between songs and mirrors the playback engine's state.
use super::*;
use crate::{services::NowPlaying, storyboard::Source};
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
        self.sound = Default::default();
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
    /// Where the video of a song is and when it starts.
    fn video_file(&self, song: &Song) -> (Option<PathBuf>, f64) {
        let video = self.prefs.video(song).filter(|_| self.prefs.videos);
        video.map_or((None, 0.), |video| {
            (media_path(&self.root, &video.file.hash), video.offset)
        })
    }
    /// The storyboard of a song. Whether its map adds one is only known after reading it.
    fn storyboard(&self, song: &Song) -> Option<Arc<Source>> {
        if !self.prefs.storyboards || song.images.is_empty() {
            return None;
        }
        let map = self.prefs.charted(song).map(|map| &map.file);
        let shared = song.storyboard.as_ref().map(|asset| &asset.hash);
        let files = map.into_iter().chain(shared);
        Some(Arc::new(Source {
            root: self.root.clone(),
            files: files
                .filter_map(|hash| media_path(&self.root, hash))
                .collect(),
            images: song.images.clone(),
            background: self.prefs.background(song).cloned(),
        }))
    }
    /// Makes a change that can give the current song another background, video or
    /// storyboard, and loads what is different.
    pub(super) fn change_media(&mut self, cx: &mut Cx, change: impl FnOnce(&mut Self)) {
        let media = |s: &Self| {
            s.song().map(|song| {
                let background = s.prefs.background(song).cloned();
                (background, s.prefs.video(song).cloned(), s.storyboard(song))
            })
        };
        let before = media(self);
        change(self);
        if self.started {
            self.load_chart(cx);
        }
        let after = media(self);
        if before == after {
            return;
        }
        let (background, video, storyboard) = before.unwrap_or_default();
        let (new_background, new_video, new_storyboard) = after.unwrap_or_default();
        if new_background != background {
            self.reload_art(cx);
        }
        if self.started && new_video != video {
            self.update_video(cx);
        }
        if new_storyboard != storyboard {
            self.update_storyboard();
        }
        self.load_debug(cx);
    }
    /// Reads the map that the visualizer follows, unless it already has.
    pub(super) fn load_chart(&mut self, cx: &mut Cx) {
        let Some(song) = self.song() else { return };
        let map = self.prefs.charted(song);
        let file = map.map(|map| map.file.clone());
        if file.is_some() && self.chart_file == file {
            return;
        }
        let bpm = map.map(|map| map.bpm).filter(|bpm| *bpm > 0.);
        let bpm = bpm.unwrap_or(song.bpm);
        let path = map.and_then(|map| media_path(&self.root, &map.file));
        self.chart_file = file;
        self.chart = Chart::tempo(bpm);
        self.chart_task = path.map(|path| {
            cx.spawn(async move |this, cx| {
                let read = async move { Chart::read(&path, bpm) };
                if let Ok(chart) = cx.background_executor().spawn(read).await {
                    let _ = this.update(cx, |this, _| this.chart = chart);
                }
            })
        });
    }
    pub(super) fn update_video(&mut self, cx: &mut Cx) {
        self.clear_video(cx);
        let Some(i) = self.current else { return };
        let (path, offset) = self.video_file(&self.songs[i]);
        if self.started {
            self.send(Command::Video { path, offset });
        } else if path.is_some() {
            self.start(i, self.position, true, cx);
        }
    }
    pub(super) fn update_storyboard(&mut self) {
        if self.started
            && let Some(song) = self.song()
        {
            self.send(Command::Storyboard(self.storyboard(song)));
        }
    }

    pub(super) fn start(&mut self, index: usize, position: f64, paused: bool, cx: &mut Cx) {
        let Some(song) = self.songs.get(index) else {
            return;
        };
        let Some(audio) = media_path(&self.root, &song.audio.hash) else {
            self.error = Some("Invalid audio hash".into());
            return;
        };
        let (video, offset) = self.video_file(song);
        let storyboard = self.storyboard(song);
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
            offset,
            storyboard,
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
        self.load_chart(cx);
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
            let artwork = song
                .and_then(|song| self.prefs.background(song))
                .and_then(|asset| media_path(&self.root, &asset.hash));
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
            self.error = Some(error.message);
            if error.fatal {
                self.started = false;
                self.playing = false;
                self.sync_services();
            }
        }
        let id = |frame: &Option<Arc<RenderImage>>| frame.as_ref().map(|frame| frame.id);
        if id(&update.frame) != id(&self.video) {
            self.clear_video(cx);
            self.video = update.frame;
        }
        self.sound = update.sound;
        if state.ended {
            self.step(false, true, cx);
        }
        if self.last_sync.elapsed() >= Duration::from_secs(1) {
            self.sync_services();
        }
        cx.notify();
    }
}
