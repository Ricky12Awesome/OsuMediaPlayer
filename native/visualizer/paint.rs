use super::{LinePosition, Mode, Settings, Style, signal::Frame};
use gpui::{
    Background, Bounds, Hsla, PathBuilder, Pixels, Point, Rgba, Window, linear_color_stop,
    linear_gradient, point, px,
};
use std::f32::consts::TAU;

pub(super) fn draw(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    settings: &Settings,
    frame: &Frame,
    colors: [Hsla; 2],
    angle: f32,
    reduced: bool,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let size = width.min(height);
    if size <= 0.0 {
        return;
    }
    let pulse = if reduced {
        0.0
    } else {
        (frame.beat.max(frame.bass * 0.25) * settings.bass_impact / 100.0
            + frame.beat * settings.beat_impact / 100.0)
            .min(1.0)
    };
    let boom = 1.0 + pulse * settings.boom * 0.009;
    let angle = settings.rotation.to_radians() + if reduced { 0.0 } else { angle };
    let mut painter = Painter {
        window,
        origin: bounds.origin,
        colors: colors.map(|color| color.into()),
        highlight: pulse * 0.95,
        opacity: settings.opacity / 100.0,
    };
    let geometry = Geometry {
        settings,
        frame,
        center: [
            width * settings.position_x / 100.0,
            height * settings.position_y / 100.0,
        ],
        length: size * settings.bar_length / 100.0,
        thickness: settings.line_thickness
            * if settings.style == Style::WireLine {
                1.5
            } else {
                1.0
            },
        offset: settings.center_offset / 100.0,
        scale: settings.scale / 100.0 * boom,
        boom,
        angle,
    };

    // Approximate a soft halo with translucent expanded paths.
    let glow = settings.glow / 100.0;
    if glow > 0.0 {
        let spread = 1.0 + glow * 14.0;
        for (radius, alpha) in [(2.0, 0.05), (1.0, 0.08), (0.4, 0.18)] {
            geometry.draw(&mut painter, width, height, radius * spread, alpha * glow);
        }
    }
    geometry.draw(&mut painter, width, height, 0.0, 1.0);
}

struct Painter<'a> {
    window: &'a mut Window,
    origin: Point<Pixels>,
    colors: [Rgba; 2],
    highlight: f32,
    opacity: f32,
}

impl Painter<'_> {
    fn color(&self, t: f32, alpha: f32) -> Hsla {
        let [a, b] = self.colors;
        let channel = |a: f32, b: f32| (a + (b - a) * t) * (1.0 - self.highlight) + self.highlight;
        Rgba {
            r: channel(a.r, b.r),
            g: channel(a.g, b.g),
            b: channel(a.b, b.b),
            a: self.opacity * alpha,
        }
        .into()
    }

    fn point(&self, [x, y]: [f32; 2]) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn polygon(
        &mut self,
        points: impl IntoIterator<Item = [f32; 2]>,
        color: impl Into<Background>,
    ) {
        let mut builder = PathBuilder::fill();
        self.contour(&mut builder, points);
        self.paint(builder, color);
    }

    fn contour(&self, builder: &mut PathBuilder, points: impl IntoIterator<Item = [f32; 2]>) {
        let mut points = points.into_iter();
        if let Some(first) = points.next() {
            builder.move_to(self.point(first));
            for point in points {
                builder.line_to(self.point(point));
            }
            builder.close();
        }
    }

    fn paint(&mut self, builder: PathBuilder, color: impl Into<Background>) {
        if let Ok(path) = builder.build() {
            self.window.paint_path(path, color);
        }
    }

    fn gradient(&self, angle: f32, first: f32, last: f32, alpha: f32) -> Background {
        linear_gradient(
            angle,
            linear_color_stop(self.color(first, alpha), 0.0),
            linear_color_stop(self.color(last, alpha), 1.0),
        )
    }
}

struct Geometry<'a> {
    settings: &'a Settings,
    frame: &'a Frame,
    center: [f32; 2],
    length: f32,
    thickness: f32,
    offset: f32,
    scale: f32,
    boom: f32,
    angle: f32,
}

impl Geometry<'_> {
    fn draw(&self, painter: &mut Painter, width: f32, height: f32, spread: f32, alpha: f32) {
        let radius = width.min(height) * self.settings.radius / 100.0;
        match self.settings.style {
            Style::Circle => self.circle(painter, radius, spread, alpha),
            Style::Ring => self.ring(painter, radius, spread, alpha),
            Style::Line | Style::WireLine | Style::RippleLine => {
                self.line(painter, width, height, spread, alpha)
            }
        }
    }

    fn circle(&self, painter: &mut Painter, radius: f32, spread: f32, alpha: f32) {
        let slot = TAU / self.settings.bar_count as f32;
        let half_width = (radius * slot * self.settings.bar_width / 100.0 - self.settings.gap)
            .max(0.5)
            * self.scale
            * 0.5
            + spread;
        for (i, &value) in self.frame.bars[..self.settings.bar_count]
            .iter()
            .enumerate()
        {
            let angle = i as f32 * slot;
            let (sin, cos) = (angle + self.angle).sin_cos();
            let amplitude = value * self.length;
            let inner =
                (radius - amplitude * self.offset - self.thickness * 0.5) * self.scale - spread;
            let outer = (radius + amplitude * (1.0 - self.offset) + self.thickness * 0.5)
                * self.scale
                + spread;
            let at = |r, tangent| {
                [
                    self.center[0] + r * cos - tangent * sin,
                    self.center[1] + r * sin + tangent * cos,
                ]
            };
            painter.polygon(
                [
                    at(inner, -half_width),
                    at(outer, -half_width),
                    at(outer, half_width),
                    at(inner, half_width),
                ],
                painter.color(0.5 - 0.5 * angle.cos(), alpha),
            );
        }
    }

    fn ring(&self, painter: &mut Painter, radius: f32, spread: f32, alpha: f32) {
        let bars = &self.frame.bars[..self.settings.bar_count];
        let count = bars.len();
        let steps = count * self.subdivisions();
        let base = (self.thickness * 0.35)
            .max(self.length * 0.02)
            .min(radius * 0.1);
        let band = |i: isize| bars[i.rem_euclid(count as isize) as usize];
        let smooth = |i| {
            (band(i - 2) + 2.0 * band(i - 1) + 3.0 * band(i) + 2.0 * band(i + 1) + band(i + 2))
                / 9.0
        };
        let edge = |index: usize, outer: bool| {
            let turn = index as f32 / steps as f32;
            let t = turn * count as f32;
            let bump = (interpolate(smooth, t).clamp(0.0, 1.0) * self.length).min(radius * 0.9);
            let radial = if outer {
                (radius + base * 0.5 + bump * (1.0 - self.offset)) * self.scale + spread
            } else {
                ((radius - base * 0.5 - bump * self.offset).max(base * 0.5) * self.scale - spread)
                    .max(0.0)
            };
            let (sin, cos) = (turn * TAU + self.angle).sin_cos();
            [self.center[0] + radial * cos, self.center[1] + radial * sin]
        };
        let mut builder = PathBuilder::fill();
        painter.contour(&mut builder, (0..steps).map(|i| edge(i, true)));
        painter.contour(&mut builder, (0..steps).rev().map(|i| edge(i, false)));
        painter.paint(
            builder,
            painter.gradient(
                (self.angle.to_degrees() - 90.0).rem_euclid(360.0),
                0.0,
                1.0,
                alpha,
            ),
        );
    }

    fn subdivisions(&self) -> usize {
        // GPUI draws at native resolution. Use this setting to scale curve tessellation.
        self.settings.resolution / 25
    }

    fn line(&self, painter: &mut Painter, width: f32, height: f32, spread: f32, alpha: f32) {
        let placement = self.settings.line_position;
        let vertical = placement.is_vertical();
        let (dimension, cross, center, anchor) = if vertical {
            (height, width, self.center[1], self.center[0])
        } else {
            (width, height, self.center[0], self.center[1])
        };
        let thickness = self.thickness * 0.5;
        let length = self.length * self.boom;
        let margin = thickness + length * self.offset;
        let (baseline, direction) = match placement {
            LinePosition::Top | LinePosition::Left => (anchor - cross * 0.5 + margin, 1.0),
            LinePosition::Bottom | LinePosition::Right => (anchor + cross * 0.5 - margin, -1.0),
            LinePosition::MiddleHorizontal => (anchor, -1.0),
            LinePosition::MiddleVertical => (anchor, 1.0),
        };
        let span = dimension * (1.0 - 2.0 * self.settings.line_padding / 100.0) * self.scale;
        let n = self.settings.bar_count;
        let slot = span / n as f32;
        let at = |along: f32, across: f32| {
            let position = center - span * 0.5 + along.clamp(0.0, span);
            let cross = baseline + across * direction;
            if vertical {
                [cross, position]
            } else {
                [position, cross]
            }
        };

        let ripple = self.settings.style == Style::RippleLine;
        if ripple || self.settings.style == Style::WireLine || self.settings.mode == Mode::Waveform
        {
            let segments = if ripple { n * self.subdivisions() } else { n };
            let edge = |index: usize, upper: bool| {
                // Band samples are at slot centers, with flat extensions to the endpoints.
                let (along, t) = if index == 0 {
                    (0.0, 0.0)
                } else if index > segments {
                    (span, (n - 1) as f32)
                } else {
                    let t = (index - 1) as f32 * (n - 1) as f32 / (segments - 1) as f32;
                    ((t + 0.5) * slot, t)
                };
                let cross = if ripple {
                    let sample = |i: isize| self.frame.bars[i.clamp(0, n as isize - 1) as usize];
                    let bump = interpolate(sample, t).clamp(0.0, 1.0) * length;
                    if upper {
                        bump * (1.0 - self.offset)
                    } else {
                        -bump * self.offset
                    }
                } else {
                    let first = t.round() as usize;
                    self.frame.trace[first] * length * 0.5
                };
                at(
                    along,
                    cross
                        + if upper {
                            thickness + spread
                        } else {
                            -thickness - spread
                        },
                )
            };
            let indices = 0..=segments + 1;
            painter.polygon(
                indices
                    .clone()
                    .map(|i| edge(i, true))
                    .chain(indices.rev().map(|i| edge(i, false))),
                painter.gradient(if vertical { 180.0 } else { 90.0 }, 0.0, 1.0, alpha),
            );
        } else {
            let half_width = (slot * self.settings.bar_width / 100.0 - self.settings.gap).max(0.5)
                * 0.5
                + spread;
            for (i, &value) in self.frame.bars[..n].iter().enumerate() {
                let center = (i as f32 + 0.5) * slot;
                let left = center - half_width;
                let right = center + half_width;
                let low = -value * length * self.offset - thickness - spread;
                let high = value * length * (1.0 - self.offset) + thickness + spread;
                painter.polygon(
                    [
                        at(left, low),
                        at(right, low),
                        at(right, high),
                        at(left, high),
                    ],
                    painter.color(center / span, alpha),
                );
            }
        }
    }
}

fn interpolate(sample: impl Fn(isize) -> f32, coordinate: f32) -> f32 {
    let index = coordinate.floor() as isize;
    let t = coordinate.fract();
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
        assert_eq!(interpolate(|_| 0.0, 0.65), 0.0);
    }
}
