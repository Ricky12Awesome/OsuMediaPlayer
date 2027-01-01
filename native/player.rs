mod analysis;
mod ffi;
pub(crate) mod probe;
mod video;

use crate::{
    artwork::Blur,
    storyboard::{self, Storyboard},
};
use analysis::Analysis;
use anyhow::Result;
use ffi::{Mpv, PlaybackEvent, flag, number};
use gpui::RenderImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use video::Video;
pub(crate) use video::VideoView;

/// A problem to show the user.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackError {
    pub message: String,
    /// The song can't play. Without its video or visualizer it still does.
    pub fatal: bool,
}

impl PlaybackError {
    fn fatal(message: String) -> Self {
        Self {
            message,
            fatal: true,
        }
    }

    /// Replaces an unread error, unless that one explains why the song stopped.
    pub fn report(self, slot: &mut Option<Self>) {
        if !slot.as_ref().is_some_and(|unread| unread.fatal) {
            *slot = Some(self);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub error: Option<PlaybackError>,
}

/// What can be heard at one moment.
#[derive(Clone, Debug, Default)]
pub struct Sound {
    /// Where in the song that is. The position can stay behind for a whole decoder packet,
    /// over 90 ms for WAV.
    pub time: Option<f64>,
    /// Linear FFT bins from 0 Hz to just below 22.05 kHz, scaled to 0–1. Empty while the
    /// analysis catches up.
    pub spectrum: Vec<f32>,
    /// The mono samples around the playhead that they come from, scaled to -1–1.
    pub waveform: Vec<f32>,
}

pub struct Player {
    muted: bool,
    // Release the visualizer's temporary audio before any device shutdown can stall.
    analysis: Option<Analysis>,
    audio: Option<Mpv>,
    video: Option<Video>,
    /// The video's latest frame, while it is visible.
    frame: Option<Arc<RenderImage>>,
    storyboard: Option<Storyboard>,
    analysis_source: Option<PathBuf>,
    volume: f64,
    position: f64,
    duration: f64,
    paused: bool,
    loaded: bool,
    eof: bool,
    // `position` is a seek target that mpv hasn't been told about.
    seeking: bool,
    error: Option<PlaybackError>,
}

impl Player {
    pub fn new(muted: bool) -> Self {
        Self {
            // Report a missing library now instead of with the first song.
            error: ffi::Api::load()
                .err()
                .map(|error| PlaybackError::fatal(format!("{error:#}"))),
            ..Self::stopped(muted, 1.0)
        }
    }

    fn stopped(muted: bool, volume: f64) -> Self {
        Self {
            muted,
            analysis: None,
            audio: None,
            video: None,
            frame: None,
            storyboard: None,
            analysis_source: None,
            volume,
            position: 0.0,
            duration: 0.0,
            paused: true,
            loaded: false,
            eof: false,
            seeking: false,
            error: None,
        }
    }

    /// A positive video offset delays video relative to audio. The next tick reports a failure.
    pub fn load(
        &mut self,
        audio: &Path,
        video: Option<&Path>,
        offset: f64,
        start: f64,
        paused: bool,
    ) {
        self.stop();
        match self.open(audio, start, paused) {
            Ok(mpv) => {
                self.audio = Some(mpv);
                self.position = start.max(0.0);
                self.paused = paused;
                self.analysis_source = Some(audio.to_path_buf());
                self.set_video(video, offset);
            }
            Err(error) => self.error = Some(PlaybackError::fatal(format!("{error:#}"))),
        }
    }

    fn open(&self, audio: &Path, start: f64, paused: bool) -> Result<Mpv> {
        anyhow::ensure!(start.is_finite(), "Invalid audio start time");
        let mut options = vec![
            (c"vid", c"no"),
            (c"keep-open", c"yes"),
            (c"audio-display", c"no"),
            (c"pause", c"yes"),
        ];
        if self.muted {
            options.extend([(c"ao", c"null"), (c"ao-null-buffer", c"0.025")]);
        }
        let mpv = Mpv::new(&options)?;
        mpv.set(c"volume", &number(self.volume * 100.0))?;
        mpv.load(audio, start.max(0.0))?;
        mpv.set(c"pause", flag(paused))?;
        Ok(mpv)
    }

    /// Records a problem that leaves the song playing.
    fn warn(&mut self, message: String) {
        PlaybackError {
            message,
            fatal: false,
        }
        .report(&mut self.error);
    }

    /// mpv refused to pause, resume or seek. A paused song has to load again to play.
    fn lost_control(&mut self, error: anyhow::Error) {
        PlaybackError {
            message: format!("Audio control: {error:#}"),
            fatal: self.paused,
        }
        .report(&mut self.error);
    }

    pub fn set_video(&mut self, video: Option<&Path>, offset: f64) {
        self.video = None;
        self.frame = None;
        let Some(path) = video.filter(|_| self.audio.is_some()) else {
            return;
        };
        match Video::new(path, offset, self.position) {
            Ok(video) => self.video = Some(video),
            Err(error) => self.warn(format!("Video setup: {error:#}")),
        }
    }

    pub fn set_storyboard(&mut self, source: Option<Arc<storyboard::Source>>) {
        self.storyboard = None;
        let Some(source) = source.filter(|_| self.audio.is_some()) else {
            return;
        };
        match Storyboard::new(source) {
            Ok(storyboard) => self.storyboard = Some(storyboard),
            Err(error) => self.warn(format!("Storyboard: {error:#}")),
        }
    }

    /// The video follows with the next tick.
    pub fn set_paused(&mut self, paused: bool) {
        let Some(audio) = &self.audio else { return };
        // A pending seek resumes playback itself, so nothing plays from the old position.
        if (paused || !self.seeking)
            && let Err(error) = audio.set(c"pause", flag(paused))
        {
            self.lost_control(error);
            return;
        }
        self.paused = paused;
    }

    pub fn set_volume(&mut self, volume: f64) {
        if !volume.is_finite() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(audio) = &self.audio
            && let Err(error) = audio.set(c"volume", &number(self.volume * 100.0))
        {
            self.lost_control(error);
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.audio.is_none() || !seconds.is_finite() {
            return;
        }
        self.position = if self.duration > 0.0 {
            seconds.clamp(0.0, self.duration)
        } else {
            seconds.max(0.0)
        };
        self.seeking = true;
        if let Some(video) = &mut self.video {
            video.seek();
        }
    }

    pub fn stop(&mut self) {
        *self = Self::stopped(self.muted, self.volume);
    }

    pub fn tick(&mut self) -> Snapshot {
        let mut ended = false;
        if let Some(audio) = &self.audio {
            for event in audio.events() {
                match event {
                    PlaybackEvent::Loaded => self.loaded = true,
                    PlaybackEvent::Error(error) => {
                        self.loaded = false;
                        self.paused = true;
                        self.error = Some(PlaybackError::fatal(format!("Audio playback: {error}")));
                    }
                    // keep-open holds the file at its end, which eof-reached reports.
                    PlaybackEvent::Eof | PlaybackEvent::Restarted => {}
                }
            }
            let mut eof = false;
            if self.loaded {
                self.duration = audio.number(c"duration").unwrap_or(self.duration);
                if self.seeking {
                    // mpv only queues a seek. Until the next tick its clock and its end of file
                    // still belong to the old position.
                    self.seeking = false;
                    if let Err(error) = audio
                        .seek(self.position)
                        .and_then(|()| audio.set(c"pause", flag(self.paused)))
                    {
                        self.lost_control(error);
                    }
                } else {
                    eof = audio.boolean(c"eof-reached").unwrap_or(false);
                    // The clock stops short of the duration, which would make the song look unfinished.
                    self.position = if eof && self.duration > 0.0 {
                        self.duration
                    } else {
                        audio.number(c"time-pos").unwrap_or(self.position)
                    };
                }
            }
            ended = eof && !self.eof;
            self.eof = eof;
            if ended {
                self.paused = true;
            }
        }
        if let Some(video) = &mut self.video
            && let Err(error) = video.sync(self.position, self.paused || self.eof || !self.loaded)
        {
            self.video = None;
            self.warn(format!("Video playback: {error:#}"));
        }
        Snapshot {
            position: self.position,
            duration: self.duration,
            paused: self.paused || self.eof,
            ended,
            error: self.error.take(),
        }
    }

    /// What to show behind everything else. Returns None while that is just the artwork.
    pub fn picture(&mut self, view: VideoView) -> Option<Arc<RenderImage>> {
        // A storyboard blurs the video together with what it draws on top.
        let composed = self.storyboard.as_ref().is_some_and(Storyboard::is_playing);
        let blur = if composed { Blur::default() } else { view.blur };
        let fresh = self.video_frame(VideoView { blur, ..view });
        if !self.video_visible() {
            self.frame = None;
        } else if fresh.is_some() {
            self.frame = fresh;
        }
        let video = self.frame.clone();
        let request = storyboard::Request {
            time: self.heard(),
            view,
            video: video.clone(),
        };
        let Some(storyboard) = &mut self.storyboard else {
            return video;
        };
        match storyboard.frame(request) {
            Ok(frame) => frame.or(video),
            Err(error) => {
                self.storyboard = None;
                self.warn(format!("Storyboard: {error:#}"));
                video
            }
        }
    }

    /// Whether the current audio time falls within the video.
    fn video_visible(&self) -> bool {
        self.video.as_ref().is_some_and(Video::visible)
    }

    /// The video's next frame. Returns None until there is a fresh one.
    fn video_frame(&mut self, view: VideoView) -> Option<Arc<RenderImage>> {
        match self.video.as_mut()?.frame(view) {
            Ok(frame) => frame,
            Err(error) => {
                self.video = None;
                self.warn(format!("Video rendering: {error:#}"));
                None
            }
        }
    }

    /// Analyzes `size` samples around the playhead.
    pub fn sound(&mut self, size: usize) -> Sound {
        if !self.loaded || self.eof {
            return Sound::default();
        }
        let time = self.heard();
        let (spectrum, waveform) = self
            .update_analysis(time, size)
            .map_or_else(Default::default, |analysis| {
                (analysis.spectrum(), analysis.waveform())
            });
        Sound {
            time: Some(time),
            spectrum,
            waveform,
        }
    }

    /// The clock of the audio output, falling back to the position during seeks and pause.
    fn heard(&self) -> f64 {
        self.audio
            .as_ref()
            .filter(|_| !self.paused)
            .and_then(|audio| audio.number(c"audio-pts"))
            .filter(|pts| *pts >= 0.0 && (*pts - self.position).abs() < 0.25)
            .unwrap_or(self.position)
    }

    pub fn clear_analysis(&mut self) {
        self.analysis = None;
    }

    fn update_analysis(&mut self, seconds: f64, size: usize) -> Option<&mut Analysis> {
        if self.analysis.as_ref().is_none_or(|a| a.size() != size) {
            self.analysis = None;
            match Analysis::new(self.analysis_source.as_deref()?, size) {
                Ok(analysis) => self.analysis = Some(analysis),
                Err(error) => {
                    self.analysis_source = None;
                    self.warn(format!("Audio analysis: {error:#}"));
                }
            }
        }
        if let Err(error) = self.analysis.as_mut()?.update(seconds, self.duration) {
            self.analysis_source = None;
            self.analysis = None;
            self.warn(format!("Audio analysis: {error:#}"));
        }
        self.analysis.as_mut()
    }
}

#[cfg(test)]
mod tests;
