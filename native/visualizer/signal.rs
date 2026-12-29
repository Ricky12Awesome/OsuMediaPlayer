use super::{FrequencyRange, FrequencyScale, Mode, Settings};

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
}

impl Signal {
    /// Moves the levels towards what is playing. Empty input counts as silence.
    pub fn update(&mut self, settings: &Settings, spectrum: &[f32], waveform: &[f32], dt: f32) {
        let gain = settings.sensitivity;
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
            Mode::Energy => targets[..bands].fill(power(waveform)),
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
                // Averaging what a point covers keeps higher frequencies from flickering.
                let start = trace_start + index * trace_len / bands;
                let end = trace_start + ((index + 1) * trace_len / bands);
                (average(waveform, start, end) * gain).clamp(-1.0, 1.0)
            } else {
                target
            };
            let duration = settings.responsiveness_ms / 1000.0;
            smooth(&mut self.frame.bars[i], target, dt, duration);
            smooth(&mut self.frame.trace[i], trace, dt, duration);
        }
        // Bars that a higher count adds later rise from the baseline.
        self.frame.bars[count..].fill(0.0);
        self.frame.trace[count..].fill(0.0);
    }
}

fn sample_value(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The mean of at least one sample.
fn average(samples: &[f32], start: usize, end: usize) -> f32 {
    let end = end.max(start + 1).min(samples.len());
    let samples = samples.get(start..end).unwrap_or_default();
    samples.iter().copied().map(sample_value).sum::<f32>() / samples.len().max(1) as f32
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
    let level = narrow + (wide - narrow) * (end - start - 1.0).clamp(0.0, 1.0);
    // Music gets quieter by some 3 dB per octave above the bass, which would leave the treble
    // half of the display flat.
    let tilt = (center * bin_hz / 500.0).max(1.0).sqrt();
    (level * tilt).powf(0.7) * 1.35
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
    fn every_band_layout_finds_a_tone_and_stays_in_range() {
        for bins in [128, 1024, 4096] {
            for bars in [8, 9, 256] {
                for (scale, _) in FrequencyScale::ALL {
                    for min in [20.0, 5000.0, 22_000.0] {
                        let range = FrequencyRange {
                            min,
                            max: NYQUIST_HZ,
                        };
                        let mut settings = Settings {
                            frequency_scale: *scale,
                            frequency_ranges: vec![range],
                            ..Settings::default()
                        };
                        settings.sanitize();
                        let mut output = vec![0.0; bars];
                        map_ranges(&vec![1.0; bins], &settings, &mut output);
                        assert!(output.iter().all(|v| v.is_finite() && *v >= 1.0));
                        map_ranges(&vec![0.0; bins], &settings, &mut output);
                        assert!(output.iter().all(|v| *v == 0.0));
                        map_ranges(&vec![f32::NAN; bins], &settings, &mut output);
                        assert!(output.iter().all(|v| *v == 0.0));
                        map_ranges(&[], &settings, &mut output);
                        assert!(output.iter().all(|v| *v == 0.0));
                    }
                }
            }
        }
        for (scale, _) in FrequencyScale::ALL {
            let settings = Settings {
                frequency_scale: *scale,
                ..Settings::default()
            };
            let peak = |hz: f32| {
                let mut spectrum = [0.0; 1024];
                spectrum[(hz / NYQUIST_HZ * 1024.0).round() as usize] = 0.5;
                let mut output = [0.0; 64];
                map_ranges(&spectrum, &settings, &mut output);
                (0..64).max_by(|&a, &b| output[a].total_cmp(&output[b]))
            };
            let peaks = [60.0, 1000.0, 4000.0, 15_900.0].map(peak);
            assert!(peaks.is_sorted() && peaks[3] == Some(63), "{peaks:?}");
        }
    }

    #[test]
    fn levels_do_not_depend_on_the_frame_rate_and_silence_settles() {
        let settings = Settings::default();
        let after = |fps: usize, seconds: f32| {
            let mut signal = Signal::default();
            let dt = 1.0 / fps as f32;
            for _ in 0..fps / 10 {
                signal.update(&settings, &[0.2; 1024], &[0.2; 2048], dt);
            }
            for _ in 0..(fps as f32 * seconds) as usize {
                signal.update(&settings, &[], &[], dt);
            }
            signal.frame
        };
        for seconds in [0.0, 0.1] {
            let (slow, fast) = (after(30, seconds), after(240, seconds));
            for (a, b) in slow.bars.iter().zip(&fast.bars) {
                assert!((a - b).abs() < 0.001, "{a} {b}");
            }
            assert!(fast.bars[0] > 0.01);
        }
        let rest = after(60, 1.0);
        assert!(rest.bars.iter().chain(&rest.trace).all(|v| v.abs() < 0.001));
        assert_eq!((rest.beat, rest.bass), (0.0, 0.0));
    }

    #[test]
    fn a_smaller_bar_count_leaves_no_stale_bars_behind() {
        let mut signal = Signal::default();
        let mut settings = Settings {
            bar_count: 256,
            ..Settings::default()
        };
        signal.update(&settings, &[0.5; 1024], &[], 1.0);
        assert!(signal.frame.bars[255] > 0.0);
        settings.bar_count = 8;
        signal.update(&settings, &[0.5; 1024], &[], 1.0);
        assert!(signal.frame.bars[7] > 0.0);
        assert!(signal.frame.bars[8..].iter().all(|v| *v == 0.0));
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
