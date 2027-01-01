use super::{LinePosition, Mode, Settings, Style, chart::Wave, signal::Frame};
use gpui::{
    Bounds, FillOptions, FillRule, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    Rgba, StrokeOptions, Window, linear_color_stop, linear_gradient, point, px,
};
use std::f32::consts::TAU;

/// Bars closer together than this merge, because a small stage could not tell them apart.
const MIN_SLOT: f32 = 3.0;

pub(super) fn draw(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    settings: &Settings,
    frame: &Frame,
    colors: [Hsla; 2],
    angle: f32,
    reduced: bool,
) {
    if bounds.is_empty() {
        return;
    }
    let [pulse, light] = [frame.pulse, frame.light].map(|v| if reduced { 0.0 } else { v });
    let angle = if reduced { 0.0 } else { angle };
    let figure = Figure::new(bounds, settings, frame, angle, pulse, window.scale_factor());

    // A beat lightens the colors.
    let colors = colors.map(|color| {
        let Rgba { r, g, b, a } = color.into();
        let light = light.min(1.0) * 0.5;
        let [r, g, b] = [r, g, b].map(|channel| channel + (1.0 - channel) * light);
        Hsla::from(Rgba { r, g, b, a })
    });
    let gradient_angle = if !settings.style.is_line() {
        (figure.angle.to_degrees() - 90.0).rem_euclid(360.0)
    } else if settings.line_position.is_vertical() {
        180.0
    } else {
        90.0
    };
    // One path for everything keeps overlapping shapes from adding up to darker spots.
    let mut layer = |path: PathBuilder, alpha: f32| {
        if let Ok(path) = path.build() {
            let [first, last] = colors.map(|color| color.opacity(alpha));
            window.paint_path(
                path,
                linear_gradient(
                    gradient_angle,
                    linear_color_stop(first, 0.0),
                    linear_color_stop(last, 1.0),
                ),
            );
        }
    };
    // Approximate a soft halo with translucent expanded copies.
    let glow = settings.glow / 100.0 * (1.0 + 0.6 * light + 0.6 * frame.lift.max(0.0));
    if glow > 0.0 {
        let spread = (1.0 + glow * 14.0) * figure.unit;
        for (radius, alpha) in [(2.0, 0.05), (1.0, 0.08), (0.4, 0.18)] {
            layer(figure.path(radius * spread), alpha * glow);
        }
    }
    for wave in frame.waves.iter().filter(|wave| wave.strength > 0.0) {
        let alpha = wave.strength * (1.0 - wave.progress).powf(1.5);
        layer(figure.wave(wave), alpha);
    }
    layer(figure.path(0.0), 1.0);
}

struct Figure<'a> {
    settings: &'a Settings,
    frame: &'a Frame,
    width: f32,
    height: f32,
    origin: Point<Pixels>,
    center: [f32; 2],
    length: f32,
    thickness: f32,
    gap: f32,
    /// The share of a bar's length that points inwards or down.
    offset: f32,
    radius: f32,
    scale: f32,
    boom: f32,
    angle: f32,
    /// Converts pixel settings, which are chosen on a full-size stage, to this one.
    unit: f32,
    density: f32,
}

impl<'a> Figure<'a> {
    fn new(
        bounds: Bounds<Pixels>,
        settings: &'a Settings,
        frame: &'a Frame,
        angle: f32,
        pulse: f32,
        density: f32,
    ) -> Self {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let size = width.min(height);
        let boom = 1.0 + (pulse * 0.009 - frame.tension * 0.004) * settings.boom;
        // Intense parts make for bigger hits, with as much room between them as ever.
        let lift = 1.0 + 0.7 * frame.lift * if frame.lift > 0.0 { 0.3 + pulse } else { 1.0 };
        let scale = settings.scale / 100.0;
        let unit = (size / 480.0).clamp(0.5, 1.0);
        Self {
            settings,
            frame,
            width,
            height,
            origin: bounds.origin,
            center: [
                width * settings.position_x / 100.0,
                height * settings.position_y / 100.0,
            ],
            length: size * settings.bar_length / 100.0 * boom * lift,
            thickness: settings.line_thickness * unit,
            gap: settings.gap * unit,
            offset: settings.center_offset / 100.0,
            radius: size * settings.radius / 100.0 * scale * boom,
            scale,
            boom,
            angle: settings.rotation.to_radians() + angle,
            unit,
            density,
        }
    }

    /// The outline, `spread` pixels larger on every side.
    fn path(&self, spread: f32) -> PathBuilder {
        match self.settings.style {
            Style::Circle => self.circle(spread),
            Style::Ring => self.ring(spread),
            Style::Line | Style::WireLine | Style::RippleLine => self.line(spread),
        }
    }

    fn at(&self, [x, y]: [f32; 2]) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn polar(&self, radius: f32, tangent: f32, angle: f32) -> Point<Pixels> {
        let (sin, cos) = (angle + self.angle).sin_cos();
        self.at([
            self.center[0] + radius * cos - tangent * sin,
            self.center[1] + radius * sin + tangent * cos,
        ])
    }

    /// Half of a bar's width within its slot.
    fn half_width(&self, slot: f32) -> f32 {
        (slot * self.settings.bar_width / 100.0 - self.gap).max(1.0) * 0.5
    }

    fn circle(&self, spread: f32) -> PathBuilder {
        let mut builder = fill();
        let around = TAU * self.radius;
        let bars = &merge(self.bars(), around)[..];
        let half_width = self.half_width(around / bars.len() as f32) + spread;
        let edge = self.thickness * 0.5 + spread;
        for (i, value) in bars.iter().enumerate() {
            let angle = (i as f32 + 0.5) / bars.len() as f32 * TAU;
            let amplitude = value * self.length * self.scale;
            let inner = (self.radius - amplitude * self.offset - edge).max(0.0);
            let outer = self.radius + amplitude * (1.0 - self.offset) + edge;
            bar(
                &mut builder,
                [inner, outer],
                [-half_width, half_width],
                spread,
                |radius, tangent| self.polar(radius, tangent, angle),
            );
        }
        builder
    }

    fn ring(&self, spread: f32) -> PathBuilder {
        let around = TAU * self.radius;
        let bars = &merge(self.bars(), around)[..];
        let count = bars.len();
        // A ring of few bands still needs enough points to look round.
        let steps = (count * self.subdivisions(around / count as f32)).max(64);
        let base = (self.thickness * 0.35)
            .max(self.length * 0.02)
            .min(self.radius * 0.1);
        let band = |i: isize| bars[i.rem_euclid(count as isize) as usize];
        let smooth = |i| {
            (band(i - 2) + 2.0 * band(i - 1) + 3.0 * band(i) + 2.0 * band(i + 1) + band(i + 2))
                / 9.0
        };
        let points = |outer: bool| {
            (0..steps).map(move |index| {
                let turn = index as f32 / steps as f32;
                let level = interpolate(smooth, turn * count as f32 - 0.5).clamp(0.0, 1.0);
                let bump = (level * self.length * self.scale).min(self.radius * 0.9);
                let radius = if outer {
                    self.radius + base * 0.5 + bump * (1.0 - self.offset) + spread
                } else {
                    let inner = self.radius - base * 0.5 - bump * self.offset;
                    (inner.max(base * 0.5) - spread).max(0.0)
                };
                self.polar(radius, 0.0, turn * TAU)
            })
        };
        let mut builder = fill();
        closed_curve(&mut builder, points(true));
        closed_curve(&mut builder, points(false).rev());
        builder
    }

    /// A shockwave on its way from the figure outwards. It gets thinner as it spreads.
    fn wave(&self, wave: &Wave) -> PathBuilder {
        let traveled = 1.0 - (1.0 - wave.progress).powi(2);
        let distance = traveled * self.width.min(self.height) * 0.45 * self.scale;
        let mut builder = stroke((6.0 * (1.0 - wave.progress)).max(1.0) * self.unit);
        if self.settings.style.is_line() {
            let baseline = self.baseline();
            let sides: &[f32] = match self.settings.line_position {
                LinePosition::MiddleHorizontal | LinePosition::MiddleVertical => &[1.0, -1.0],
                _ => &[1.0],
            };
            for side in sides {
                builder.move_to(self.along(&baseline, 0.0, distance * side));
                builder.line_to(self.along(&baseline, baseline.span, distance * side));
            }
        } else {
            let radius = self.radius + distance;
            let points = (0..64).map(|i| self.polar(radius, 0.0, i as f32 / 64.0 * TAU));
            closed_curve(&mut builder, points);
        }
        builder
    }

    fn baseline(&self) -> Baseline {
        let placement = self.settings.line_position;
        let vertical = placement.is_vertical();
        let (dimension, cross, center, anchor) = if vertical {
            (self.height, self.width, self.center[1], self.center[0])
        } else {
            (self.width, self.height, self.center[0], self.center[1])
        };
        let margin = self.thickness * 0.5 + self.length * self.offset;
        let (position, direction) = match placement {
            LinePosition::Top | LinePosition::Left => (anchor - cross * 0.5 + margin, 1.0),
            LinePosition::Bottom | LinePosition::Right => (anchor + cross * 0.5 - margin, -1.0),
            LinePosition::MiddleHorizontal => (anchor, -1.0),
            LinePosition::MiddleVertical => (anchor, 1.0),
        };
        let span =
            dimension * (1.0 - 2.0 * self.settings.line_padding / 100.0) * self.scale * self.boom;
        Baseline {
            vertical,
            position,
            direction,
            start: center - span * 0.5,
            span,
        }
    }

    fn along(&self, line: &Baseline, along: f32, across: f32) -> Point<Pixels> {
        let across = line.position + across * line.direction;
        self.at(if line.vertical {
            [across, line.start + along]
        } else {
            [line.start + along, across]
        })
    }

    fn line(&self, spread: f32) -> PathBuilder {
        let half = self.thickness * 0.5;
        let baseline = self.baseline();
        let Baseline {
            vertical,
            start,
            span,
            ..
        } = baseline;
        let at = |along: f32, across: f32| self.along(&baseline, along, across);

        let wire = self.settings.style == Style::WireLine || self.settings.mode == Mode::Waveform;
        if self.settings.style == Style::RippleLine {
            let bars = &merge(self.bars(), span)[..];
            let slot = span / bars.len() as f32;
            let steps = bars.len() * self.subdivisions(slot);
            let sample = |i: isize| bars[i.clamp(0, bars.len() as isize - 1) as usize];
            let points = |upper: bool| {
                let (share, edge) = if upper {
                    (1.0 - self.offset, half + spread)
                } else {
                    (-self.offset, -half - spread)
                };
                (0..=steps).map(move |index| {
                    let along = index as f32 / steps as f32;
                    let level = interpolate(sample, along * bars.len() as f32 - 0.5);
                    at(
                        along * span,
                        level.clamp(0.0, 1.0) * self.length * share + edge,
                    )
                })
            };
            let mut builder = fill();
            builder.move_to(at(0.0, 0.0));
            curve(&mut builder, points(true));
            curve(&mut builder, points(false).rev());
            builder.close();
            builder
        } else if wire {
            let trace = &self.frame.trace[..self.settings.bar_count];
            let slot = span / trace.len() as f32;
            let height = |value: f32| value * self.length * 0.5;
            let mut builder = stroke((self.thickness * 1.5).max(1.0) + spread * 2.0);
            // Samples sit at slot centers, with flat extensions to both ends.
            builder.move_to(at(0.0, height(trace[0])));
            let centers = trace
                .iter()
                .enumerate()
                .map(|(i, value)| at((i as f32 + 0.5) * slot, height(*value)));
            curve(&mut builder, centers);
            builder.line_to(at(span, height(trace[trace.len() - 1])));
            builder
        } else {
            let bars = &merge(self.bars(), span)[..];
            let slot = span / bars.len() as f32;
            // Whole device pixels keep the sides sharp and the bars equally wide.
            let snap = |value: f32| (value * self.density).round() / self.density;
            let origin = start
                + f32::from(if vertical {
                    self.origin.y
                } else {
                    self.origin.x
                });
            let width = snap(self.half_width(slot) * 2.0).max(1.0 / self.density);
            let mut builder = fill();
            for (i, value) in bars.iter().enumerate() {
                let center = (i as f32 + 0.5) * slot;
                let left = snap(origin + center - width * 0.5) - origin;
                let amplitude = value * self.length;
                bar(
                    &mut builder,
                    [
                        -amplitude * self.offset - half - spread,
                        amplitude * (1.0 - self.offset) + half + spread,
                    ],
                    [left - spread, left + width + spread],
                    spread,
                    |across, along| at(along, across),
                );
            }
            builder
        }
    }

    fn bars(&self) -> &[f32] {
        &self.frame.bars[..self.settings.bar_count]
    }

    /// Curve points per band. More of them follow the peaks more closely.
    fn subdivisions(&self, slot: f32) -> usize {
        (self.settings.resolution / 25).min((slot / MIN_SLOT).ceil() as usize)
    }
}

/// Where the bars of a line stand and which way they point.
struct Baseline {
    vertical: bool,
    position: f32,
    direction: f32,
    start: f32,
    span: f32,
}

fn stroke(line_width: f32) -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

/// Overlapping bars unite instead of canceling each other out.
fn fill() -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }))
}

/// Keeps the loudest of the neighbors that share a slot when `length` is too short for all.
fn merge(bars: &[f32], length: f32) -> Vec<f32> {
    let count = ((length / MIN_SLOT) as usize).clamp(1, bars.len());
    let start = |slot| slot * bars.len() / count;
    (0..count)
        .map(|slot| bars[start(slot)..start(slot + 1)].iter().copied())
        .map(|slot| slot.fold(0.0, f32::max))
        .collect()
}

/// Adds a bar with rounded corners. `at` maps a position along and across it to the window.
fn bar(
    builder: &mut PathBuilder,
    [low, high]: [f32; 2],
    [left, right]: [f32; 2],
    spread: f32,
    at: impl Fn(f32, f32) -> Point<Pixels>,
) {
    let radius = ((right - left) * 0.5)
        .min((high - low) * 0.5)
        .min(3.0 + spread);
    builder.move_to(at(low + radius, left));
    builder.line_to(at(high - radius, left));
    builder.curve_to(at(high, left + radius), at(high, left));
    builder.line_to(at(high, right - radius));
    builder.curve_to(at(high - radius, right), at(high, right));
    builder.line_to(at(low + radius, right));
    builder.curve_to(at(low, right - radius), at(low, right));
    builder.line_to(at(low, left + radius));
    builder.curve_to(at(low + radius, left), at(low, left));
    builder.close();
}

fn middle(a: Point<Pixels>, b: Point<Pixels>) -> Point<Pixels> {
    point((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

/// Continues with a line to the first point and a smooth curve to the last one. It bends at the
/// points without passing beyond them, so silence stays flat.
fn curve(builder: &mut PathBuilder, mut points: impl Iterator<Item = Point<Pixels>>) {
    let Some(mut previous) = points.next() else {
        return;
    };
    builder.line_to(previous);
    for next in points {
        builder.curve_to(middle(previous, next), previous);
        previous = next;
    }
    builder.line_to(previous);
}

fn closed_curve(builder: &mut PathBuilder, points: impl Iterator<Item = Point<Pixels>> + Clone) {
    let mut ends = points.clone().chain(points.clone().take(1));
    let Some(mut previous) = ends.next() else {
        return;
    };
    for (index, next) in ends.enumerate() {
        let to = middle(previous, next);
        if index == 0 {
            builder.move_to(to);
        } else {
            builder.curve_to(to, previous);
        }
        previous = next;
    }
    // The loop ends where the curve bends around the first point.
    if let Some(second) = points.clone().nth(1) {
        builder.curve_to(middle(previous, second), previous);
    }
    builder.close();
}

fn interpolate(sample: impl Fn(isize) -> f32, coordinate: f32) -> f32 {
    let index = coordinate.floor() as isize;
    let t = coordinate - coordinate.floor();
    let [a, b, c, d] = [
        sample(index - 1),
        sample(index),
        sample(index + 1),
        sample(index + 2),
    ];
    b + 0.5
        * t
        * ((-a + c) + t * ((2.0 * a - 5.0 * b + 4.0 * c - d) + t * (-a + 3.0 * b - 3.0 * c + d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_joins_at_band_centers_and_preserves_silence() {
        let sample = |index| (index as f32).sin();
        assert_eq!(interpolate(sample, 2.0), sample(2));
        assert!((interpolate(sample, 1.9999) - sample(2)).abs() < 0.001);
        assert!((interpolate(sample, -0.0001) - sample(0)).abs() < 0.001);
        assert_eq!(interpolate(|_| 0.0, 0.65), 0.0);
    }

    #[test]
    fn crowded_bars_merge_into_their_loudest() {
        let bars: Vec<f32> = (0..256).map(|i| i as f32 / 256.0).collect();
        assert_eq!(merge(&bars, 2000.0), bars);
        let merged = merge(&bars, 300.0);
        assert_eq!(merged.len(), 100);
        assert_eq!(merged[99], bars[255]);
        assert!(merged.is_sorted());
        assert_eq!(merge(&bars, 0.0), [bars[255]]);
    }

    #[test]
    fn every_style_builds_at_any_size_and_with_extreme_settings() {
        let mut frame = Frame::default();
        for level in [0.0, 1.0] {
            frame.bars.fill(level);
            frame.trace.fill(-level);
            for (width, height) in [(1.0, 1.0), (360.0, 190.0), (3840.0, 2160.0)] {
                let bounds =
                    gpui::bounds(point(px(0.0), px(0.0)), gpui::size(px(width), px(height)));
                for (style, name) in Style::ALL {
                    for (line_position, _) in LinePosition::ALL {
                        for (bar_count, extreme) in [(8, 0.0), (64, 50.0), (256, 100.0)] {
                            let mut settings = Settings {
                                style: *style,
                                line_position: *line_position,
                                bar_count,
                                gap: extreme,
                                radius: extreme,
                                scale: extreme,
                                bar_length: extreme,
                                center_offset: extreme,
                                line_padding: extreme,
                                ..Settings::default()
                            };
                            settings.sanitize();
                            let figure = Figure::new(bounds, &settings, &frame, 1.0, 1.0, 1.25);
                            for spread in [0.0, 30.0] {
                                let path = figure.path(spread).build();
                                assert!(path.is_ok(), "{name} {settings:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}
