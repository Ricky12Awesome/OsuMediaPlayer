use super::ffi::{Api, Mpv, PlaybackEvent, number};
use anyhow::Result;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    ffi::CString,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const RATE: f64 = 44_100.0;
const WINDOW_SECONDS: f64 = 8.0;
const WINDOW_BYTES: usize = (RATE * WINDOW_SECONDS) as usize * 2;
const PREFETCH_SECONDS: f64 = 0.75;

pub(super) struct Analysis {
    // Drop the private output directory before waiting for libmpv to terminate.
    _scratch: tempfile::TempDir,
    decoder: Mpv,
    pcm: PathBuf,
    source: PathBuf,
    start: Option<f64>,
    pending: Option<f64>,
    data: Vec<u8>,
    samples: Vec<f32>,
    position: Option<usize>,
    fft: Arc<dyn Fft<f32>>,
    fft_input: Vec<Complex32>,
    fft_scratch: Vec<Complex32>,
    hann: Vec<f32>,
    spectrum: Vec<f32>,
}

impl Analysis {
    pub fn new(api: Arc<Api>, source: &Path, size: usize) -> Result<Self> {
        anyhow::ensure!(
            matches!(size, 256 | 512 | 1024 | 2048 | 4096 | 8192),
            "Invalid analysis window"
        );
        let source = source.canonicalize()?;
        let scratch = tempfile::tempdir()?;
        let pcm = scratch.path().join("samples.pcm");
        let output = CString::new(pcm.as_os_str().as_encoded_bytes())?;
        let decoder = Mpv::new(
            api,
            &[
                (c"ao", c"pcm"),
                (c"ao-pcm-file", &output),
                (c"ao-pcm-waveheader", c"no"),
                (c"audio-format", c"s16"),
                (c"audio-samplerate", c"44100"),
                (c"audio-channels", c"mono"),
                (c"vid", c"no"),
                (c"length", &number(WINDOW_SECONDS)),
            ],
        )?;
        let fft = FftPlanner::new().plan_fft_forward(size);
        Ok(Self {
            _scratch: scratch,
            decoder,
            pcm,
            source,
            start: None,
            pending: None,
            data: Vec::with_capacity(WINDOW_BYTES),
            samples: Vec::new(),
            position: None,
            fft_scratch: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            fft,
            fft_input: vec![Complex32::default(); size],
            hann: (0..size)
                .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / size as f32).cos())
                .collect(),
            spectrum: Vec::new(),
        })
    }

    fn decode(&mut self, seconds: f64) -> Result<()> {
        if self.pending.is_some() {
            self.decoder.command(&[c"stop"])?;
            self.decoder.events();
        }
        match fs::remove_file(&self.pcm) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let start = (seconds - 0.25).max(0.0);
        self.decoder.load(&self.source, start)?;
        self.pending = Some(start);
        Ok(())
    }

    pub fn update(&mut self, seconds: f64, duration: f64) -> Result<()> {
        let size = self.fft.len();
        let half_window = size as f64 / (2.0 * RATE);
        let sample_start = (seconds - half_window).max(0.0);
        let covers =
            |start: f64| start <= sample_start && seconds + half_window <= start + WINDOW_SECONDS;
        for event in self.decoder.events() {
            match event {
                PlaybackEvent::Eof => {
                    if let Some(start) = self.pending.take().filter(|&start| covers(start)) {
                        // Reuse one bounded mono window across all frames in this interval.
                        self.data.clear();
                        File::open(&self.pcm)?
                            .take(WINDOW_BYTES as u64)
                            .read_to_end(&mut self.data)?;
                        self.start = Some(start);
                        self.position = None;
                    }
                }
                PlaybackEvent::Error(error) => anyhow::bail!("{error}"),
                PlaybackEvent::Loaded => {}
            }
        }
        let Some(start) = self.start.filter(|&start| covers(start)) else {
            if !self.pending.is_some_and(covers) {
                self.decode(seconds)?;
            }
            self.samples.clear();
            self.spectrum.clear();
            self.position = None;
            return Ok(());
        };
        // Keep sampling this window while mpv decodes an overlapping replacement.
        let end = start + WINDOW_SECONDS;
        if self.pending.is_none()
            && seconds >= end - PREFETCH_SECONDS
            && (duration <= 0.0 || duration + half_window > end)
        {
            self.decode(seconds)?;
        }
        let position = ((sample_start - start) * RATE) as usize;
        if self.position == Some(position) {
            return Ok(());
        }
        self.position = Some(position);
        let bytes = self.data.get(position * 2..).unwrap_or_default();
        self.samples.clear();
        self.samples.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .take(size)
                .map(|pair| f32::from(i16::from_ne_bytes(*pair)) / 32768.0),
        );
        self.samples.resize(size, 0.0);
        self.spectrum.clear();
        Ok(())
    }

    pub fn size(&self) -> usize {
        self.fft.len()
    }
    pub fn spectrum(&mut self) -> Vec<f32> {
        let size = self.fft.len();
        if !self.samples.is_empty() && self.spectrum.is_empty() {
            for (i, value) in self.fft_input.iter_mut().enumerate() {
                *value = Complex32::new(self.samples[i] * self.hann[i], 0.0);
            }
            self.fft
                .process_with_scratch(&mut self.fft_input, &mut self.fft_scratch);
            self.spectrum.extend(
                self.fft_input[..size / 2]
                    .iter()
                    .map(|bin| (bin.norm() * (4.0 / size as f32)).min(1.0)),
            );
        }
        self.spectrum.clone()
    }

    pub fn waveform(&self) -> Vec<f32> {
        self.samples.clone()
    }
}
