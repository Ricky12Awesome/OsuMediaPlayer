use super::ffi::{Api, Mpv, PlaybackEvent, number};
use anyhow::Result;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

const RATE: f64 = 44_100.0;
const MAX_SIZE: usize = 8192;
const WINDOW_SECONDS: f64 = 8.0;

pub(super) struct Analysis {
    decoder: Mpv,
    _scratch: tempfile::TempDir,
    pcm: PathBuf,
    source: PathBuf,
    start: Option<f64>,
    complete: bool,
    samples: Vec<f32>,
    position: Option<u64>,
    fft: Arc<dyn Fft<f32>>,
    fft_input: Vec<Complex32>,
    fft_scratch: Vec<Complex32>,
    hann: Vec<f32>,
    spectrum: Vec<f32>,
}

impl Analysis {
    pub fn new(api: Rc<Api>, source: &Path, size: usize) -> Result<Self> {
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
            decoder,
            _scratch: scratch,
            pcm,
            source,
            start: None,
            complete: false,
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

    pub fn update(&mut self, seconds: f64) -> Result<()> {
        for event in self.decoder.events() {
            match event {
                PlaybackEvent::Eof => self.complete = true,
                PlaybackEvent::Error(error) => anyhow::bail!("{error}"),
                PlaybackEvent::Loaded => self.complete = false,
            }
        }
        let size = self.fft.len();
        let half_window = size as f64 / (2.0 * RATE);
        let sample_start = (seconds - half_window).max(0.0);
        if self.start.is_none_or(|start| {
            sample_start < start || seconds + half_window >= start + WINDOW_SECONDS
        }) {
            self.decoder.command(&[c"stop"])?;
            match fs::remove_file(&self.pcm) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            let start = (seconds - 0.25).max(0.0);
            self.decoder.load(&self.source, start)?;
            self.start = Some(start);
            self.complete = false;
            self.position = None;
            self.samples.clear();
            self.spectrum.clear();
        }
        let position = ((sample_start - self.start.unwrap_or_default()).max(0.0) * RATE) as u64;
        if self.position == Some(position) {
            return Ok(());
        }
        let Ok(mut file) = File::open(&self.pcm) else {
            return Ok(());
        };
        let mut data = [0; MAX_SIZE * 2];
        let bytes = &mut data[..size * 2];
        file.seek(SeekFrom::Start(position * 2))?;
        let mut count = 0;
        while count < bytes.len() {
            let read = file.read(&mut bytes[count..])?;
            if read == 0 {
                break;
            }
            count += read;
        }
        if count < bytes.len() && !self.complete {
            return Ok(());
        }
        self.position = Some(position);
        self.samples.clear();
        self.samples.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f32::from(i16::from_ne_bytes([pair[0], pair[1]])) / 32768.0),
        );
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
