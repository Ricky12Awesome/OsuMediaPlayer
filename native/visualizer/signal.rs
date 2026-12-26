use super::{FrequencyRange, FrequencyScale, Mode, Settings};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{f32::consts::TAU, sync::Arc};

const MAX_BARS: usize = 256;
const NYQUIST_HZ: f32 = 22_050.0;

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub bars: [f32; MAX_BARS],
    pub trace: [f32; MAX_BARS],
    pub bass: f32,
    pub beat: f32,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            bars: [0.0; MAX_BARS],
            trace: [0.0; MAX_BARS],
            bass: 0.0,
            beat: 0.0,
        }
    }
}

#[derive(Default)]
pub(super) struct Signal {
    pub frame: Frame,
    previous_bass: f32,
    bass_average: f32,
    beat_age: Option<f32>,
    fft: Option<AnalysisFft>,
}

impl Signal {
    pub fn clear(&mut self) {
        self.frame = Frame::default();
        self.previous_bass = 0.0;
        self.bass_average = 0.0;
        self.beat_age = None;
    }

    pub fn update(&mut self, settings: &Settings, spectrum: &[f32], waveform: &[f32], dt: f32) {
        let waveform = &waveform[waveform.len().saturating_sub(settings.fft_size)..];
        let spectrum = if !waveform.is_empty() && spectrum.len() != settings.fft_size / 2 {
            if self
                .fft
                .as_ref()
                .is_none_or(|fft| fft.input.len() != settings.fft_size)
            {
                self.fft = Some(AnalysisFft::new(settings.fft_size));
            }
            self.fft.as_mut().unwrap().spectrum(waveform)
        } else {
            spectrum
        };
        let rms = power(waveform);
        let gain = settings.sensitivity;
        let energy = (rms * gain).min(1.0);
        let bass = band(
            spectrum,
            &FrequencyRange {
                min: 30.0,
                max: 180.0,
            },
            false,
            0,
            1,
        );
        self.frame.bass = (bass * gain).tanh();
        self.beat_age = self.beat_age.map(|age| age + dt);
        if bass > 0.15
            && bass - self.previous_bass > 0.04
            && bass > self.bass_average * 1.2
            && self.beat_age.is_none_or(|age| age >= 0.14)
        {
            self.beat_age = Some(0.0);
        }
        self.bass_average += (bass - self.bass_average) * (dt / 0.5).min(1.0);
        self.previous_bass = bass;
        self.frame.beat = self.beat_age.map_or(0.0, |age| (1.0 - age / 0.3).max(0.0));

        let count = settings.bar_count;
        let bands = if settings.mirror {
            count.div_ceil(2)
        } else {
            count
        };
        let mut targets = [0.0; MAX_BARS];
        match settings.mode {
            Mode::Spectrum => map_ranges(spectrum, settings, &mut targets[..bands]),
            Mode::Waveform if !waveform.is_empty() => {
                for (index, target) in targets[..bands].iter_mut().enumerate() {
                    let start = index * waveform.len() / bands;
                    let end = ((index + 1) * waveform.len() / bands).max(start + 1);
                    *target = power(&waveform[start..end]) * std::f32::consts::SQRT_2;
                }
            }
            Mode::Waveform => {}
            Mode::Energy => targets[..bands].fill(energy / gain),
        }

        let trace_len = waveform.len().min(1024);
        let window_start = waveform.len() - trace_len;
        let trace_start = (window_start.saturating_sub(trace_len).max(1)..=window_start)
            .rev()
            .find(|&i| waveform[i - 1] <= 0.0 && waveform[i] > 0.0)
            .unwrap_or(window_start);
        for i in 0..count {
            let mut index = if settings.mirror {
                i.min(count - 1 - i)
            } else {
                i
            };
            if settings.reverse {
                index = bands - 1 - index;
            }
            let level = targets[index] * gain;
            let target = if settings.mode == Mode::Spectrum {
                level.tanh()
            } else {
                level.min(1.0)
            };
            let trace = if settings.mode == Mode::Waveform {
                let sample = trace_start + index * trace_len.saturating_sub(1) / (bands - 1).max(1);
                (sample_value(waveform.get(sample).copied().unwrap_or_default()) * gain)
                    .clamp(-1.0, 1.0)
            } else {
                target
            };
            let duration = settings.responsiveness_ms / 1000.0;
            smooth(&mut self.frame.bars[i], target, dt, duration);
            smooth(&mut self.frame.trace[i], trace, dt, duration);
        }
    }
}

fn sample_value(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn power(samples: &[f32]) -> f32 {
    (samples
        .iter()
        .map(|&value| sample_value(value).powi(2))
        .sum::<f32>()
        / samples.len().max(1) as f32)
        .sqrt()
}

fn smooth(value: &mut f32, target: f32, dt: f32, duration: f32) {
    if duration == 0.0 {
        *value = target;
        return;
    }
    let speed = if target > *value { 3.0 } else { 2.0 };
    let fraction = -(-dt * speed / duration).exp_m1();
    *value += (target - *value) * fraction;
}

fn map_ranges(spectrum: &[f32], settings: &Settings, output: &mut [f32]) {
    let ranges = &settings.frequency_ranges;
    let log = settings.frequency_scale == FrequencyScale::Log;
    let count = output.len();
    if ranges.len() > count {
        for (i, value) in output.iter_mut().enumerate() {
            *value = band(spectrum, &ranges[i * ranges.len() / count], log, 0, 1);
        }
        return;
    }
    let base = count / ranges.len();
    let extra = count % ranges.len();
    let mut offset = 0;
    for (i, range) in ranges.iter().enumerate() {
        let n = base + usize::from(i < extra);
        for j in 0..n {
            output[offset + j] = band(spectrum, range, log, j, n);
        }
        offset += n;
    }
}

fn band(spectrum: &[f32], range: &FrequencyRange, log: bool, index: usize, count: usize) -> f32 {
    if spectrum.is_empty() || range.min >= NYQUIST_HZ {
        return 0.0;
    }
    let bin_hz = NYQUIST_HZ / spectrum.len() as f32;
    let high = range.max.min(NYQUIST_HZ);
    let log_range = (high / range.min).ln();
    let log_step = range.min * log_range / count as f32;
    let linear_step = (high - range.min) / count as f32;
    let blend = if log && linear_step > log_step {
        ((bin_hz * 0.55 - log_step) / (linear_step - log_step)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bin_at = |i| {
        let t = i as f32 / count as f32;
        let linear = range.min + (high - range.min) * t;
        let logarithmic = range.min * (log_range * t).exp();
        (if log {
            logarithmic + (linear - logarithmic) * blend
        } else {
            linear
        }) / bin_hz
    };
    let start = bin_at(index);
    let end = bin_at(index + 1);
    let first = (start.floor() as usize).min(spectrum.len() - 1);
    let last = (end.ceil() as usize).clamp(first + 1, spectrum.len());
    let amplitude = |i: usize| sample_value(spectrum[i.min(spectrum.len() - 1)]).max(0.0);
    let mut peak: f32 = 0.0;
    let mut sum = 0.0;
    for i in first..last {
        let value = amplitude(i);
        peak = peak.max(value);
        sum += value * value;
    }
    let wide = 0.7 * peak + 0.3 * (sum / (last - first) as f32).sqrt();
    let center = (start + end) * 0.5;
    let left = center.floor() as usize;
    let narrow = amplitude(left) + (amplitude(left + 1) - amplitude(left)) * center.fract();
    (narrow + (wide - narrow) * (end - start - 1.0).clamp(0.0, 1.0)).powf(0.7) * 1.35
}

struct AnalysisFft {
    plan: Arc<dyn Fft<f32>>,
    input: Vec<Complex32>,
    scratch: Vec<Complex32>,
    bins: Vec<f32>,
}

impl AnalysisFft {
    fn new(size: usize) -> Self {
        let plan = FftPlanner::new().plan_fft_forward(size);
        Self {
            input: vec![Complex32::ZERO; size],
            scratch: vec![Complex32::ZERO; plan.get_inplace_scratch_len()],
            bins: vec![0.0; size / 2],
            plan,
        }
    }

    fn spectrum(&mut self, waveform: &[f32]) -> &[f32] {
        let count = waveform.len();
        for (i, (&sample, bin)) in waveform.iter().zip(&mut self.input).enumerate() {
            let hann = 0.5 - 0.5 * (TAU * i as f32 / count as f32).cos();
            *bin = Complex32::new(sample_value(sample) * hann, 0.0);
        }
        self.input[count..].fill(Complex32::ZERO);
        self.plan
            .process_with_scratch(&mut self.input, &mut self.scratch);
        for (bin, frequency) in self.bins.iter_mut().zip(&self.input) {
            *bin = (frequency.norm() * (4.0 / count as f32)).min(1.0);
        }
        &self.bins
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_mirror_keeps_signed_trace_and_reverse_flips_it() {
        let mut signal = Signal::default();
        let mut settings = Settings {
            mode: Mode::Waveform,
            bar_count: 9,
            mirror: true,
            sensitivity: 1.0,
            responsiveness_ms: 0.0,
            ..Settings::default()
        };
        let wave = [-0.8, -0.2, 0.1, 0.4, 0.7];
        signal.update(&settings, &[], &wave, 0.0);
        assert_eq!(
            &signal.frame.trace[..9],
            &[-0.8, -0.2, 0.1, 0.4, 0.7, 0.4, 0.1, -0.2, -0.8]
        );
        settings.reverse = true;
        signal.update(&settings, &[], &wave, 0.0);
        assert_eq!(
            &signal.frame.trace[..9],
            &[0.7, 0.4, 0.1, -0.2, -0.8, -0.2, 0.1, 0.4, 0.7]
        );
        signal.clear();
        assert_eq!(signal.frame.trace, [0.0; MAX_BARS]);
    }

    #[test]
    fn frequency_ranges_select_peaks_and_exclude_unavailable_frequencies() {
        let mut bins = [0.0; 220];
        bins[10] = 1.0;
        let settings = Settings {
            frequency_ranges: vec![
                FrequencyRange {
                    min: 900.0,
                    max: 1100.0,
                },
                FrequencyRange {
                    min: 23000.0,
                    max: 26000.0,
                },
            ],
            ..Settings::default()
        };
        let mut bands = [0.0; 2];
        map_ranges(&bins, &settings, &mut bands);
        assert!(bands[0] > 0.8);
        assert_eq!(bands[1], 0.0);
    }

    #[test]
    fn resized_fft_preserves_tone_frequency() {
        let waveform: Vec<_> = (0..256)
            .map(|i| (TAU * 16.0 * i as f32 / 256.0).sin())
            .collect();
        let mut fft = AnalysisFft::new(1024);
        let spectrum = fft.spectrum(&waveform);
        let peak = spectrum
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b));
        assert_eq!(peak.map(|(index, _)| index), Some(64));
    }

    #[test]
    fn smoothing_attacks_faster_than_it_releases() {
        let (mut rising, mut falling) = (0.0, 1.0);
        smooth(&mut rising, 1.0, 0.02, 0.08);
        smooth(&mut falling, 0.0, 0.02, 0.08);
        assert!(rising > 1.0 - falling);
        assert!(rising > 0.0 && rising < 1.0);
    }
}
