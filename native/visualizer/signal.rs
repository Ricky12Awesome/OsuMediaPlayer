use super::{
    FrequencyRange, FrequencyScale, Mode, Settings,
    chart::{MAX_WAVES, Moment, Wave},
};
use crate::engine::Sound;

const MAX_BARS: usize = 256;
const NYQUIST_HZ: f32 = 22_050.0;
/// How much further than the sound itself the bars rise and drop when it changes.
const PUNCH: [f32; 2] = [0.6, 1.2];
/// What counts as loud adapts to the song within this many seconds.
const LOUDNESS_SECONDS: f32 = 10.0;

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub bars: [f32; MAX_BARS],
    pub trace: [f32; MAX_BARS],
    /// How far beats and notes swell the figure.
    pub pulse: f32,
    /// How far beats alone lighten it. Runs of notes are fast enough to flicker.
    pub light: f32,
    /// How far it draws together before a highlight of the song.
    pub tension: f32,
    /// How intense this part of the song is, from below 0 for a calm one up to 1.
    pub lift: f32,
    pub waves: [Wave; MAX_WAVES],
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            bars: [0.0; MAX_BARS],
            trace: [0.0; MAX_BARS],
            pulse: 0.0,
            light: 0.0,
            tension: 0.0,
            lift: 0.0,
            waves: Default::default(),
        }
    }
}

pub(super) struct Signal {
    pub frame: Frame,
    /// The bars and the trace before any notes touch them.
    bars: [f32; MAX_BARS],
    trace: [f32; MAX_BARS],
    /// What each band has recently been like.
    average: [f32; MAX_BARS],
    loudness: Level,
    bass: Level,
    onsets: Onsets,
}

impl Default for Signal {
    fn default() -> Self {
        Self {
            frame: Frame::default(),
            bars: [0.0; MAX_BARS],
            trace: [0.0; MAX_BARS],
            average: [0.0; MAX_BARS],
            loudness: Level::new(0.05),
            bass: Level::new(0.15),
            onsets: Onsets::default(),
        }
    }
}

impl Signal {
    /// Moves the levels towards what is playing. An empty sound counts as silence. `beat` is
    /// the length of one, if known, and `moment` what a map says about this part of the song.
    pub fn update(
        &mut self,
        settings: &Settings,
        sound: &Sound,
        beat: Option<f32>,
        moment: Option<&Moment>,
        dt: f32,
    ) {
        self.follow(settings, sound, dt);
        let bass = band(
            &sound.spectrum,
            &FrequencyRange {
                min: 30.0,
                max: 180.0,
            },
            false,
            0,
            1,
        );
        let heard = self.onsets.update(bass, beat, dt);
        let kick = self.bass.update(bass, dt);
        let loudness = self.loudness.update(power(&sound.waveform), dt);

        // The map knows when something happens, the sound how much of it there is. While the
        // sound is not analyzed yet, after seeking, the map has to do.
        let loudness = if sound.time.is_some() && sound.waveform.is_empty() {
            0.5
        } else {
            (loudness * 2.0).min(1.0)
        };
        let (mut strike, mut note, mut lift, mut tension) = (heard, 0.0, 0.0, 0.0);
        self.frame.waves = Default::default();
        if let Some(moment) = moment {
            let parts = settings.section_impact / 100.0;
            let beat = moment.beat * (0.6 + 0.4 * kick) * (0.85 + 0.15 * moment.kiai);
            strike = (beat * loudness).max(1.25 * moment.drop * parts);
            note = 0.5 * moment.note * loudness * settings.note_impact / 100.0;
            lift = (moment.energy - 0.4) * parts;
            tension = moment.tension * parts;
            self.frame.waves = moment.waves.map(|wave| Wave {
                strength: wave.strength * loudness * settings.shockwaves / 100.0,
                ..wave
            });
        }
        let bass = (bass * settings.sensitivity).tanh();
        let pulse = |strike: f32| {
            let pulse =
                strike.max(bass * 0.25) * settings.bass_impact + strike * settings.beat_impact;
            (pulse / 100.0).min(1.25)
        };
        fall(&mut self.frame.pulse, pulse(strike.max(note)), dt);
        fall(&mut self.frame.light, pulse(strike), dt);
        fall(&mut self.frame.tension, tension, dt);
        smooth(&mut self.frame.lift, lift, dt, 0.2);
        self.touch(settings, moment, 0.5 + 0.5 * loudness);
    }

    /// Follows the sound alone.
    fn follow(&mut self, settings: &Settings, sound: &Sound, dt: f32) {
        let Sound {
            spectrum, waveform, ..
        } = sound;
        let gain = settings.sensitivity;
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
        if settings.mode != Mode::Waveform {
            for (target, average) in targets[..bands].iter_mut().zip(&mut self.average) {
                // Music today is about equally loud throughout. Its changes are what moves.
                let level = *target;
                if *average == 0.0 {
                    *average = level;
                }
                let change = level - *average;
                *target = (level + change * PUNCH[usize::from(change < 0.0)]).max(0.0);
                *average += (level - *average) * -(-dt / 0.35).exp_m1();
            }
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
            smooth(&mut self.bars[i], target, dt, duration);
            smooth(&mut self.trace[i], trace, dt, duration);
        }
        // Bars that a higher count adds later rise from the baseline.
        self.bars[count..].fill(0.0);
        self.trace[count..].fill(0.0);
        self.average[bands..].fill(0.0);
    }

    /// Pushes the bars out where the map has its notes.
    fn touch(&mut self, settings: &Settings, moment: Option<&Moment>, strength: f32) {
        self.frame.bars = self.bars;
        self.frame.trace = self.trace;
        let strength = 0.7 * strength * settings.note_impact / 100.0;
        let Some(moment) = moment.filter(|_| strength > 0.0) else {
            return;
        };
        let round = !settings.style.is_line();
        // The first bar of a circle sits at its starting angle.
        let start = if round {
            settings.rotation / 360.0
        } else {
            0.0
        };
        let count = settings.bar_count;
        for i in 0..count {
            let bar = (i as f32 + 0.5) / count as f32;
            let mut rest = 1.0;
            for touch in moment.touches.iter().filter(|touch| touch.strength > 0.0) {
                let reach = 2.0 * touch.width.max(0.75 / count as f32);
                let near = |bar: f32| {
                    let mut distance = (bar + start - touch.at).abs();
                    if round {
                        distance = distance.rem_euclid(1.0);
                        distance = distance.min(1.0 - distance);
                    }
                    (1.0 - (distance / reach).powi(2)).max(0.0).powi(2)
                };
                let near = if settings.mirror {
                    near(bar).max(near(1.0 - bar))
                } else {
                    near(bar)
                };
                rest *= 1.0 - (near * touch.strength * strength).min(1.0);
            }
            let bar = &mut self.frame.bars[i];
            *bar = 1.0 - (1.0 - *bar) * rest;
            let trace = &mut self.frame.trace[i];
            *trace = if settings.mode == Mode::Waveform {
                (*trace * (3.0 - 2.0 * rest)).clamp(-1.0, 1.0)
            } else {
                *bar
            };
        }
    }
}

/// Measures something against the loudest it has recently been.
struct Level {
    peak: f32,
    floor: f32,
    value: f32,
}

impl Level {
    /// Anything quieter than `floor` never counts as loud.
    fn new(floor: f32) -> Self {
        Self {
            peak: floor,
            floor,
            value: 0.0,
        }
    }

    fn update(&mut self, input: f32, dt: f32) -> f32 {
        self.peak = (self.peak * (-dt / LOUDNESS_SECONDS).exp())
            .max(self.floor)
            .max(input);
        self.value = (self.value * (-dt / 0.2).exp()).max(input / self.peak);
        self.value
    }
}

/// Finds beats by ear, for songs without a map that has them.
#[derive(Default)]
struct Onsets {
    previous: f32,
    average: f32,
    age: Option<f32>,
}

impl Onsets {
    /// The strength of the last beat, falling from 1 to 0. The tempo tells apart a beat from
    /// what follows it.
    fn update(&mut self, bass: f32, beat: Option<f32>, dt: f32) -> f32 {
        let apart = beat.map_or(0.14, |beat| (beat * 0.45).clamp(0.14, 0.3));
        let length = beat.map_or(0.3, |beat| (beat * 0.6).clamp(0.2, 0.45));
        self.age = self.age.map(|age| age + dt);
        if bass > 0.15
            && bass - self.previous > 0.04
            && bass > self.average * 1.2
            && self.age.is_none_or(|age| age >= apart)
        {
            self.age = Some(0.0);
        }
        self.average += (bass - self.average) * (dt / 0.5).min(1.0);
        self.previous = bass;
        self.age.map_or(0.0, |age| (1.0 - age / length).max(0.0))
    }
}

/// Rises at once. A map can end a beat at any time, for example with a pause, so this
/// limits how fast it falls.
fn fall(value: &mut f32, target: f32, dt: f32) {
    *value = (*value * (-dt / 0.06).exp()).max(target);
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
    let speed = if target > *value { 6.0 } else { 2.2 };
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
    use crate::visualizer::chart::Touch;

    fn update(signal: &mut Signal, settings: &Settings, bins: &[f32], wave: &[f32], dt: f32) {
        let sound = Sound {
            time: None,
            spectrum: bins.into(),
            waveform: wave.into(),
        };
        signal.update(settings, &sound, None, None, dt);
    }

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
        update(&mut signal, &settings, &[], &wave, 0.0);
        assert_eq!(
            &signal.frame.trace[..9],
            &[-0.8, -0.2, 0.1, 0.4, 0.7, 0.4, 0.1, -0.2, -0.8]
        );
        settings.reverse = true;
        update(&mut signal, &settings, &[], &wave, 0.0);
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
                update(&mut signal, &settings, &[0.2; 1024], &[0.2; 2048], dt);
            }
            for _ in 0..(fps as f32 * seconds) as usize {
                update(&mut signal, &settings, &[], &[], dt);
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
        assert!(rest.pulse < 0.001);
    }

    #[test]
    fn map_beats_need_music_and_grow_with_it() {
        let settings = Settings::default();
        let moment = Moment {
            beat: 1.0,
            note: 1.0,
            energy: 0.4,
            ..Moment::default()
        };
        let pulse = |bass: f32, loudness: f32| {
            let mut signal = Signal::default();
            let sound = |level: f32, bass: f32| Sound {
                time: Some(0.0),
                spectrum: vec![bass; 1024],
                waveform: vec![level; 2048],
            };
            // The song has been loud before.
            signal.update(&settings, &sound(0.5, 0.5), None, None, 1.0);
            for _ in 0..60 {
                signal.update(&settings, &sound(loudness, bass), None, None, 1.0 / 60.0);
            }
            signal.update(
                &settings,
                &sound(loudness, bass),
                None,
                Some(&moment),
                1.0 / 60.0,
            );
            signal.frame.pulse
        };
        let (silent, quiet, loud) = (pulse(0.0, 0.0), pulse(0.05, 0.05), pulse(0.5, 0.5));
        assert!(silent < 0.02, "{silent}");
        assert!(quiet > silent && loud > 2.0 * quiet, "{quiet} {loud}");
    }

    #[test]
    fn notes_push_out_the_bars_beside_them() {
        let mut settings = Settings {
            bar_count: 64,
            mirror: false,
            rotation: 0.0,
            ..Settings::default()
        };
        let mut moment = Moment::default();
        moment.touches[0] = Touch {
            at: 0.25,
            width: 0.05,
            strength: 1.0,
        };
        let pushed = |settings: &Settings, moment: &Moment| {
            let mut signal = Signal::default();
            let silence = Sound {
                time: Some(0.0),
                ..Sound::default()
            };
            signal.update(settings, &silence, None, Some(moment), 0.016);
            let bars = signal.frame.bars[..64].iter().enumerate();
            let pushed: Vec<_> = bars
                .filter(|(_, bar)| **bar > 0.2)
                .map(|(i, _)| i)
                .collect();
            pushed
        };
        assert_eq!(pushed(&settings, &moment), (13..=18).collect::<Vec<_>>());
        // A circle starts elsewhere, and wraps around.
        settings.rotation = 90.0;
        assert_eq!(pushed(&settings, &moment), [0, 1, 2, 61, 62, 63]);
        settings.style = crate::visualizer::Style::Line;
        settings.mirror = true;
        let both: Vec<_> = (13..=18).chain(45..=50).collect();
        assert_eq!(pushed(&settings, &moment), both);
        settings.note_impact = 0.0;
        assert!(pushed(&settings, &moment).is_empty());
    }

    #[test]
    fn the_tempo_keeps_echoes_from_counting_as_beats() {
        // Every beat of 0.5 seconds has an echo 0.18 seconds later.
        let beats = |tempo| {
            let mut onsets = Onsets::default();
            let strikes = (0..240).filter(|i| {
                let bass = f32::from([0, 1, 11, 12].contains(&(i % 30))) * 0.6;
                onsets.update(bass, tempo, 1.0 / 60.0) == 1.0
            });
            strikes.count()
        };
        assert_eq!((beats(None), beats(Some(0.5))), (16, 8));
    }

    #[test]
    fn a_smaller_bar_count_leaves_no_stale_bars_behind() {
        let mut signal = Signal::default();
        let mut settings = Settings {
            bar_count: 256,
            ..Settings::default()
        };
        update(&mut signal, &settings, &[0.5; 1024], &[], 1.0);
        assert!(signal.frame.bars[255] > 0.0);
        settings.bar_count = 8;
        update(&mut signal, &settings, &[0.5; 1024], &[], 1.0);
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
