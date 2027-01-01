mod chart;
mod paint;
mod settings;
mod signal;

pub use chart::Chart;
pub use settings::{
    ColorMode, FFT_SIZES, FRAME_RATES, FrequencyRange, FrequencyScale, LinePosition, Mode,
    RESOLUTIONS, Settings, Style,
};

use crate::engine::Sound;
use gpui::{AnyElement, App, Hsla, Instant, IntoElement, Styled, canvas, rgb};
use std::{f32::consts::TAU, time::Duration};

#[derive(Default)]
pub struct Visualizer {
    /// The settings as they came in, and sanitized.
    settings: Option<(Settings, std::sync::Arc<Settings>)>,
    signal: signal::Signal,
    clock: FrameClock,
    angle: f32,
    /// From hidden at 0 to fully shown at 1.
    presence: f32,
}

const FADE_SECONDS: f32 = 0.25;
/// Roughly how long a frame takes from the engine to the screen.
const DISPLAY_DELAY: f64 = 0.016;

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
    /// Draws over the whole parent. It fades out once playback stops, then draws nothing and
    /// requests no more frames.
    pub fn render(
        &mut self,
        settings: &Settings,
        playing: bool,
        sound: &Sound,
        chart: &Chart,
        theme: [Hsla; 2],
        cx: &App,
    ) -> Option<AnyElement> {
        if !settings.enabled || !(playing || self.presence > 0.0) {
            *self = Self::default();
            return None;
        }
        let changed = !matches!(&self.settings, Some((source, _)) if source == settings);
        if changed {
            let mut sanitized = settings.clone();
            sanitized.sanitize();
            self.settings = Some((settings.clone(), sanitized.into()));
        }
        let settings = self.settings.as_ref()?.1.clone();
        let reduced = settings.respect_reduced_motion && cx.reduce_motion();
        let now = cx.background_executor().now();
        if let Some(dt) = self.clock.advance(now, settings.max_fps, changed) {
            let time = sound
                .time
                .filter(|_| settings.follow_map && !reduced && chart.is_timed());
            let moment = time.map(|t| chart.at(t + DISPLAY_DELAY, !settings.style.is_line()));
            self.signal
                .update(&settings, sound, chart.beat_seconds(), moment.as_ref(), dt);
            // The beat pushes a rotation along.
            let speed = settings.rotation_speed.to_radians() * (1.0 + self.signal.frame.pulse);
            self.angle = (self.angle + speed * dt.min(0.1)).rem_euclid(TAU);
            let step = if reduced { 1.0 } else { dt / FADE_SECONDS };
            self.presence = if playing {
                (self.presence + step).min(1.0)
            } else {
                (self.presence - step).max(0.0)
            };
        }

        let custom = settings.color_mode == ColorMode::Custom;
        let opacity = settings.opacity / 100.0 * self.presence;
        let colors =
            [&settings.color1, &settings.color2].map(|color| parse_color(color).filter(|_| custom));
        let colors = [0, 1].map(|i| colors[i].unwrap_or(theme[i]).opacity(opacity));
        let frame = self.signal.frame;
        let angle = self.angle;
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    // Playback updates drive the frames until it stops.
                    if !playing {
                        window.request_animation_frame();
                    }
                    if opacity > 0.0 {
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            paint::draw(window, bounds, &settings, &frame, colors, angle, reduced);
                        });
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element(),
        )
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
    use gpui::HeadlessAppContext;

    #[test]
    fn it_fades_out_after_playback_and_then_rests() {
        let text = gpui_platform::current_text_system();
        let mut cx = HeadlessAppContext::new(text);
        let mut visualizer = Visualizer::default();
        let mut render = |wait: u64, playing: bool, reduced: bool, settings: &Settings| {
            let sound = Sound {
                spectrum: vec![0.5; if playing { 1024 } else { 0 }],
                ..Sound::default()
            };
            let theme = [rgb(0xff0000).into(); 2];
            cx.advance_clock(Duration::from_millis(wait));
            cx.update(|cx| {
                cx.set_reduce_motion(reduced);
                let chart = Chart::default();
                let drawn = visualizer.render(settings, playing, &sound, &chart, theme, cx);
                (drawn.is_some(), visualizer.presence)
            })
        };
        let settings = Settings {
            max_fps: 0,
            ..Settings::default()
        };
        assert_eq!(render(0, false, false, &settings), (false, 0.0));
        let (drawn, first) = render(0, true, false, &settings);
        assert!(drawn && first > 0.0 && first < 1.0);
        assert_eq!(render(300, true, false, &settings), (true, 1.0));
        let (drawn, fading) = render(20, false, false, &settings);
        assert!(drawn && fading < 1.0);
        render(300, false, false, &settings);
        assert_eq!(render(0, false, false, &settings), (false, 0.0));

        // Reduced motion skips the fade, and turning it off hides it at once.
        assert_eq!(render(0, true, true, &settings), (true, 1.0));
        render(0, false, true, &settings);
        assert_eq!(render(0, false, true, &settings), (false, 0.0));
        render(0, true, true, &settings);
        let off = Settings {
            enabled: false,
            ..settings
        };
        assert_eq!(render(0, true, true, &off), (false, 0.0));
    }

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
    #[test]
    fn unsorted_ranges_keep_the_frame_limit() {
        let mut cx = gpui::HeadlessAppContext::new(gpui_platform::current_text_system());
        let range = |min, max| FrequencyRange { min, max };
        let settings = Settings {
            max_fps: 30,
            frequency_ranges: vec![range(2000., 22050.), range(20., 1000.)],
            ..Settings::default()
        };
        let mut visualizer = Visualizer::default();
        let mut render = || {
            cx.update(|cx| {
                let (sound, chart) = Default::default();
                visualizer.render(&settings, true, &sound, &chart, [Hsla::default(); 2], cx);
            });
            visualizer.clock.sampled_at
        };
        // Far less than a frame at the limit passes in between.
        assert_eq!(render(), render());
    }
}
