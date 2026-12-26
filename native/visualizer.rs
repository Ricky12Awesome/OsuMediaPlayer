mod paint;
mod settings;
mod signal;

pub use settings::{
    ColorMode, FFT_SIZES, FRAME_RATES, FrequencyRange, FrequencyScale, LinePosition, Mode,
    RESOLUTIONS, Settings, Style,
};

use gpui::{AnyElement, Hsla, IntoElement, Styled, canvas, rgb};
use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Visualizer {
    settings: Option<std::sync::Arc<Settings>>,
    signal: signal::Signal,
    clock: FrameClock,
    angle: f32,
}

#[derive(Default)]
struct FrameClock {
    sampled_at: Option<Instant>,
    deadline: Option<Instant>,
}

impl FrameClock {
    fn advance(&mut self, now: Instant, fps: usize, force: bool) -> Option<f32> {
        if fps == 0 {
            self.deadline = None;
        } else {
            let interval = Duration::from_secs_f64(1.0 / fps as f64);
            let deadline = self.deadline.unwrap_or(now);
            // Allow a little presentation jitter. Keep the original phase so a
            // slightly early or late frame doesn't shift all subsequent deadlines.
            let early = now + interval / 4;
            if !force && early < deadline {
                return None;
            }
            self.deadline = Some(if force || early >= deadline + interval {
                now + interval
            } else {
                deadline + interval
            });
        }
        let last = self.sampled_at.replace(now);
        Some(last.map_or(1.0 / 60.0, |last| (now - last).as_secs_f32()))
    }
}

impl Visualizer {
    /// Spectrum bins are DC-first and evenly spaced across the 22.05 kHz Nyquist band.
    pub fn render(
        &mut self,
        settings: &Settings,
        spectrum: &[f32],
        waveform: &[f32],
        accent: Hsla,
        secondary: Hsla,
    ) -> AnyElement {
        let changed = self.settings.as_deref() != Some(settings);
        if changed {
            let mut settings = settings.clone();
            settings.sanitize();
            if self.settings.as_ref().is_some_and(|previous| {
                previous.bar_count != settings.bar_count
                    || previous.mode != settings.mode
                    || previous.fft_size != settings.fft_size
            }) {
                self.signal = signal::Signal::default();
                self.clock = FrameClock::default();
            }
            self.settings = Some(settings.into());
        }
        let settings = self.settings.as_ref().unwrap();
        let active = settings.enabled && !(spectrum.is_empty() && waveform.is_empty());
        if !active {
            self.signal.clear();
            self.clock = FrameClock::default();
        } else if let Some(dt) = self
            .clock
            .advance(Instant::now(), settings.max_fps, changed)
        {
            self.signal.update(settings, spectrum, waveform, dt);
            self.angle =
                (self.angle + settings.rotation_speed.to_radians() * dt.min(0.1)).rem_euclid(TAU);
        }

        let frame = self.signal.frame;
        let angle = self.angle;
        let settings = settings.clone();
        let colors = if settings.color_mode == ColorMode::Custom {
            [
                parse_color(&settings.color1).unwrap_or(accent),
                parse_color(&settings.color2).unwrap_or(secondary),
            ]
        } else {
            [accent, secondary]
        };
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if settings.enabled && settings.opacity > 0.0 {
                    let reduced = settings.respect_reduced_motion && cx.reduce_motion();
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        paint::draw(window, bounds, &settings, &frame, colors, angle, reduced);
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }
}

fn parse_color(color: &str) -> Option<Hsla> {
    let hex = color.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| rgb(u32::from_str_radix(hex, 16).unwrap()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_limits_keep_their_phase_at_the_playback_tick_rate() {
        let start = Instant::now();
        for fps in [30, 60] {
            let mut clock = FrameClock::default();
            let frames = (0..=125)
                .filter(|i| {
                    let now = start + Duration::from_millis(i * 16);
                    clock.advance(now, fps, false).is_some()
                })
                .count();
            assert_eq!(frames, 1 + 2 * fps);
        }
    }

    #[test]
    fn jitter_does_not_skip_a_refresh_and_stalls_do_not_cause_bursts() {
        let mut clock = FrameClock::default();
        let start = Instant::now();
        for millis in [0, 15, 34, 49, 68, 81, 100, 650] {
            let now = start + Duration::from_millis(millis);
            assert!(clock.advance(now, 60, false).unwrap() > 0.);
        }
        let now = start + Duration::from_millis(651);
        assert_eq!(clock.advance(now, 60, false), None);
        assert!(clock.advance(now, 30, true).is_some());
        assert_eq!(clock.advance(now, 30, false), None);
        assert!(clock.advance(now, 0, false).is_some());
    }
}
