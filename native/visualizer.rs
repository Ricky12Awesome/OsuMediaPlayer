mod paint;
mod settings;
mod signal;

pub use settings::{FrequencyRange, Settings};

use gpui::{AnyElement, Hsla, IntoElement, Styled, canvas, rgb};
use std::{f32::consts::TAU, time::Instant};

#[derive(Default)]
pub struct Visualizer {
    settings: Option<std::sync::Arc<Settings>>,
    signal: signal::Signal,
    sampled_at: Option<Instant>,
    angle: f32,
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
                self.sampled_at = None;
            }
            self.settings = Some(settings.into());
        }
        let settings = self.settings.as_ref().unwrap();
        let active = settings.enabled && !(spectrum.is_empty() && waveform.is_empty());
        if !active {
            self.signal.clear();
            self.sampled_at = None;
        } else {
            let now = Instant::now();
            let elapsed = self.sampled_at.map(|last| (now - last).as_secs_f32());
            if changed
                || settings.max_fps == 0
                || elapsed.is_none_or(|dt| dt >= 1.0 / settings.max_fps as f32 - 0.0005)
            {
                let dt = elapsed.unwrap_or_default();
                self.signal.update(settings, spectrum, waveform, dt);
                self.angle = (self.angle + settings.rotation_speed.to_radians() * dt.min(0.1))
                    .rem_euclid(TAU);
                self.sampled_at = Some(now);
            }
        }

        let frame = self.signal.frame;
        let angle = self.angle;
        let settings = settings.clone();
        let colors = if settings.color_mode == "custom" {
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
