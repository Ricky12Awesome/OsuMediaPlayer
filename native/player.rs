mod analysis;
mod ffi;
pub(crate) mod probe;
mod video;

use analysis::Analysis;
use anyhow::Result;
use ffi::{Api, Mpv, PlaybackEvent, flag, number};
use gpui::RenderImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use video::Video;
pub(crate) use video::VideoView;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub error: Option<String>,
}

pub struct Player {
    api: Arc<Api>,
    muted: bool,
    // Release the visualizer's temporary audio before any device shutdown can stall.
    analysis: Option<Analysis>,
    audio: Option<Mpv>,
    video: Option<Video>,
    analysis_source: Option<PathBuf>,
    volume: f64,
    speed: f64,
    preserve_pitch: bool,
    position: f64,
    duration: f64,
    paused: bool,
    loaded: bool,
    eof: bool,
    requested_seek: Option<f64>,
    error: Option<String>,
}

impl Player {
    pub fn new(muted: bool) -> Result<Self> {
        Ok(Self {
            api: Api::load()?,
            muted,
            analysis: None,
            audio: None,
            video: None,
            analysis_source: None,
            volume: 1.0,
            speed: 1.0,
            preserve_pitch: true,
            position: 0.0,
            duration: 0.0,
            paused: true,
            loaded: false,
            eof: false,
            requested_seek: None,
            error: None,
        })
    }

    /// A positive video offset delays video relative to audio.
    #[cfg(test)]
    pub fn load(
        &mut self,
        audio: &Path,
        video: Option<&Path>,
        offset: f64,
        start: f64,
    ) -> Result<()> {
        self.load_paused(audio, video, offset, start, false)
    }

    pub fn load_paused(
        &mut self,
        audio: &Path,
        video: Option<&Path>,
        offset: f64,
        start: f64,
        paused: bool,
    ) -> Result<()> {
        self.stop();
        anyhow::ensure!(start.is_finite(), "Invalid audio start time");
        let start = start.max(0.0);
        let mut options = vec![
            (c"vid", c"no"),
            (c"keep-open", c"yes"),
            (c"audio-display", c"no"),
            (c"pause", c"yes"),
        ];
        if self.muted {
            options.extend([(c"ao", c"null"), (c"ao-null-buffer", c"0.025")]);
        }
        let mpv = Mpv::new(self.api.clone(), &options)?;
        mpv.set(c"volume", &number(self.volume * 100.0))?;
        mpv.set(c"speed", &number(self.speed))?;
        mpv.set(c"audio-pitch-correction", flag(self.preserve_pitch))?;
        mpv.load(audio, start)?;
        mpv.set(c"pause", flag(paused))?;
        self.audio = Some(mpv);
        self.position = start;
        self.set_video(video, offset);
        self.paused = paused;
        self.analysis_source = Some(audio.to_path_buf());
        Ok(())
    }

    pub fn set_video(&mut self, video: Option<&Path>, offset: f64) {
        self.video = video.and_then(|path| {
            if !offset.is_finite() {
                self.error = Some("Video setup: invalid offset".into());
                return None;
            }
            match Video::new(self.api.clone(), path, offset, self.position, self.speed) {
                Ok(video) => Some(video),
                Err(error) => {
                    self.error = Some(format!("Video setup: {error:#}"));
                    None
                }
            }
        });
    }

    pub fn set_paused(&mut self, paused: bool) {
        if let Some(audio) = &self.audio {
            if let Err(error) = audio.set(c"pause", flag(paused)) {
                self.error = Some(error.to_string());
                return;
            }
            self.paused = paused;
            if let Some(video) = &mut self.video
                && let Err(error) = video.set_paused(paused || self.eof || !video.visible())
            {
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn set_volume(&mut self, volume: f64) {
        if !volume.is_finite() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(audio) = &self.audio
            && let Err(error) = audio.set(c"volume", &number(self.volume * 100.0))
        {
            self.error = Some(error.to_string());
        }
    }

    #[cfg(test)]
    pub fn set_speed(&mut self, rate: f64, preserve_pitch: bool) {
        if !rate.is_finite() || rate <= 0.0 {
            return;
        }
        self.speed = rate.clamp(0.01, 100.0);
        self.preserve_pitch = preserve_pitch;
        if let Some(audio) = &self.audio
            && let Err(error) = audio
                .set(c"audio-pitch-correction", flag(preserve_pitch))
                .and_then(|()| audio.set(c"speed", &number(self.speed)))
        {
            self.error = Some(error.to_string());
        }
        if let Some(video) = &self.video
            && let Err(error) = video.set_speed(self.speed)
        {
            self.error = Some(error.to_string());
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.audio.is_none() || !seconds.is_finite() {
            return;
        }
        let target = if self.duration > 0.0 {
            seconds.clamp(0.0, self.duration)
        } else {
            seconds.max(0.0)
        };
        self.position = target;
        self.requested_seek = Some(target);
        if let Some(video) = &mut self.video {
            video.seek();
        }
        self.apply_seek();
    }

    fn apply_seek(&mut self) {
        if !self.loaded {
            return;
        }
        if let (Some(audio), Some(target)) = (&self.audio, self.requested_seek.take())
            && let Err(error) = audio
                .seek(target)
                .and_then(|()| audio.set(c"pause", flag(self.paused)))
        {
            self.error = Some(error.to_string());
        }
    }

    pub fn stop(&mut self) {
        self.video = None;
        self.audio = None;
        self.clear_analysis();
        self.analysis_source = None;
        self.position = 0.0;
        self.duration = 0.0;
        self.paused = true;
        self.loaded = false;
        self.eof = false;
        self.requested_seek = None;
        self.error = None;
    }

    pub fn tick(&mut self) -> Snapshot {
        let mut ended = false;
        if let Some(audio) = &self.audio {
            let mut event_eof = false;
            for event in audio.events() {
                match event {
                    PlaybackEvent::Loaded => self.loaded = true,
                    PlaybackEvent::Eof => event_eof = true,
                    PlaybackEvent::Error(error) => {
                        self.loaded = false;
                        self.paused = true;
                        self.error = Some(format!("Audio playback: {error}"));
                    }
                }
            }
            if self.loaded {
                self.duration = audio.number(c"duration").unwrap_or(self.duration);
                if self.requested_seek.is_none() {
                    self.position = audio.number(c"time-pos").unwrap_or(self.position);
                }
            }
            let eof = event_eof || audio.boolean(c"eof-reached").unwrap_or(false);
            ended = eof && !self.eof;
            self.eof = eof;
            if ended {
                self.paused = true;
                if self.duration > 0.0 {
                    self.position = self.duration;
                }
            }
        }
        self.apply_seek();
        if let Some(video) = &mut self.video
            && let Err(error) = video.sync(self.position, self.paused || self.eof || !self.loaded)
        {
            self.video = None;
            self.error = Some(format!("Video playback: {error:#}"));
        }
        Snapshot {
            position: self.position,
            duration: self.duration,
            paused: self.paused || self.eof,
            ended,
            error: self.error.take(),
        }
    }

    /// Whether the current audio time falls within the video. Clear retained
    /// images when this becomes false, since frame() only returns fresh images.
    pub fn video_visible(&self) -> bool {
        self.video.as_ref().is_some_and(Video::visible)
    }

    #[cfg(test)]
    pub fn frame(&mut self, width: u32, height: u32) -> Option<Arc<RenderImage>> {
        self.video_frame(&Arc::new(VideoView {
            width,
            height,
            ..Default::default()
        }))
    }

    pub fn video_frame(&mut self, view: &Arc<VideoView>) -> Option<Arc<RenderImage>> {
        match self.video.as_mut()?.frame(view) {
            Ok(frame) => frame,
            Err(error) => {
                self.video = None;
                self.error = Some(format!("Video rendering: {error:#}"));
                None
            }
        }
    }

    /// Returns linear FFT bins from 0 Hz to just below 22.05 kHz, scaled to 0–1.
    #[cfg(test)]
    pub fn spectrum(&mut self) -> Vec<f32> {
        self.update_analysis(2048)
            .map_or_else(Vec::new, Analysis::spectrum)
    }

    /// Returns 2048 mono PCM samples around the playhead, scaled to -1–1.
    #[cfg(test)]
    pub fn waveform(&mut self) -> Vec<f32> {
        self.update_analysis(2048)
            .map_or_else(Vec::new, |analysis| analysis.waveform())
    }

    pub fn signals(&mut self, size: usize) -> (Vec<f32>, Vec<f32>) {
        self.update_analysis(size)
            .map_or_else(Default::default, |analysis| {
                (analysis.spectrum(), analysis.waveform())
            })
    }

    pub fn clear_analysis(&mut self) {
        self.analysis = None;
    }

    fn update_analysis(&mut self, size: usize) -> Option<&mut Analysis> {
        if !self.loaded || self.eof {
            return None;
        }
        if self.analysis.as_ref().is_none_or(|a| a.size() != size) {
            self.analysis = None;
            match Analysis::new(self.api.clone(), self.analysis_source.as_deref()?, size) {
                Ok(analysis) => self.analysis = Some(analysis),
                Err(error) => {
                    self.analysis_source = None;
                    self.error = Some(format!("Audio analysis: {error:#}"));
                }
            }
        }
        // time-pos can stay fixed for an entire decoder packet (over 90 ms for WAV).
        // Sample at the audio output clock, falling back during seeks and pause.
        let seconds = self
            .audio
            .as_ref()
            .filter(|_| !self.paused)
            .and_then(|audio| audio.number(c"audio-pts"))
            .filter(|pts| *pts >= 0.0 && (*pts - self.position).abs() < 0.25)
            .unwrap_or(self.position);
        if let Err(error) = self.analysis.as_mut()?.update(seconds, self.duration) {
            self.analysis_source = None;
            self.analysis = None;
            self.error = Some(format!("Audio analysis: {error:#}"));
        }
        self.analysis.as_mut()
    }
}

#[cfg(test)]
mod tests;
