//! The visualizer tab and the color picker.
use super::*;
use visualizer::{ColorMode, LinePosition, Mode, Style};

impl Music {
    /// A card that folds down to its title.
    fn group(&self, title: &'static str, cx: &Cx, rows: impl FnOnce(Div) -> Div) -> Div {
        let t = theme(cx);
        let open = self.panel.expanded.contains(title);
        let header = button(title, cx, move |s, _, _| {
            if !s.panel.expanded.remove(title) {
                s.panel.expanded.insert(title);
            }
        })
        .aria_expanded(open)
        .justify_between()
        .h(r(36.))
        .mx(r(4.))
        .px(r(INSET - 4.))
        .child(div().title().child(title));
        let header = animate(header, open, move |d, f| {
            d.bg(t.hover.opacity(f.hover)).child(
                row()
                    .text_color(mix(t.dim, t.text, f.hover))
                    .child(chevron(15., f.selected)),
            )
        });
        card(cx).child(header).when(open, rows)
    }

    pub(super) fn visual_settings(&self, cx: &Cx) -> Div {
        let v = &self.prefs.visualizer;
        let general = card(cx)
            .child(self.toggle_setting(
                "Audio visualizer",
                v.enabled,
                |p, v| p.visualizer.enabled = v,
                cx,
            ))
            .when(v.enabled, |d| {
                d.child(self.choice(
                    "Style",
                    Style::ALL,
                    v.style,
                    |p, v| p.visualizer.style = v,
                    cx,
                ))
            });
        let file = card(cx)
            .child(self.transfer(true, "Settings file", cx))
            .child(setting(
                name("Default settings"),
                small_action("Restore", cx, |s, _, cx| {
                    // Otherwise the field would write its value over the default.
                    s.panel.editing = None;
                    s.set(cx, |p| {
                        p.visualizer = visualizer::Settings {
                            enabled: p.visualizer.enabled,
                            ..Default::default()
                        }
                    });
                }),
            ));
        col()
            .child(general)
            .when(v.enabled, |d| d.child(self.visual_groups(cx)))
            .child(section("Import and export", file))
    }

    /// Only shows what changes the picture in the current style and modes.
    fn visual_groups(&self, cx: &Cx) -> Div {
        let v = &self.prefs.visualizer;
        let slider = |range| self.slider(range, cx);
        let line = v.style.is_line();
        // Waveforms turn bars along a line into a single trace.
        let trace =
            v.style == Style::WireLine || (v.style == Style::Line && v.mode == Mode::Waveform);
        let bars = !trace && matches!(v.style, Style::Circle | Style::Line);
        let curve = matches!(v.style, Style::Ring | Style::RippleLine);
        let middle = matches!(
            v.line_position,
            LinePosition::MiddleHorizontal | LinePosition::MiddleVertical
        );

        let shape = |d: Div| {
            d.child(slider(range!(
                "Bars / bumps",
                "",
                8.,
                256.,
                1.,
                visualizer.bar_count
            )))
            .when(bars, |d| {
                d.child(slider(range!(
                    "Bar width",
                    "%",
                    10.,
                    100.,
                    1.,
                    visualizer.bar_width
                )))
                .child(slider(range!(
                    "Gap",
                    " px",
                    0.,
                    40.,
                    0.5,
                    visualizer.gap
                )))
            })
            .child(slider(range!(
                "Length",
                "%",
                0.,
                100.,
                1.,
                visualizer.bar_length
            )))
            .when(!(trace && middle), |d| {
                d.child(slider(range!(
                    "Center offset",
                    "%",
                    0.,
                    100.,
                    1.,
                    visualizer.center_offset
                )))
            })
            .child(slider(range!(
                "Thickness",
                " px",
                0.5,
                12.,
                0.5,
                visualizer.line_thickness
            )))
            // Every bar shows the same level in this mode.
            .when(v.mode != Mode::Energy, |d| {
                d.child(self.toggle_setting(
                    "Mirror frequencies",
                    v.mirror,
                    |p, v| p.visualizer.mirror = v,
                    cx,
                ))
                .child(self.toggle_setting(
                    "Reverse frequencies",
                    v.reverse,
                    |p, v| p.visualizer.reverse = v,
                    cx,
                ))
            })
        };
        let position = |d: Div| {
            d.when(line, |d| {
                d.child(self.choice(
                    "Placement",
                    LinePosition::ALL,
                    v.line_position,
                    |p, v| p.visualizer.line_position = v,
                    cx,
                ))
                .child(slider(range!(
                    "Padding",
                    "%",
                    0.,
                    40.,
                    1.,
                    visualizer.line_padding
                )))
            })
            .child(slider(range!("Size", "%", 25., 150., 1., visualizer.scale)))
            .when(!line, |d| {
                d.child(slider(range!(
                    "Radius",
                    "%",
                    1.,
                    45.,
                    1.,
                    visualizer.radius
                )))
            })
            .child(slider(range!(
                "Horizontal position",
                "%",
                0.,
                100.,
                1.,
                visualizer.position_x
            )))
            .child(slider(range!(
                "Vertical position",
                "%",
                0.,
                100.,
                1.,
                visualizer.position_y
            )))
            .when(!line, |d| {
                d.child(slider(range!(
                    "Starting angle",
                    "°",
                    0.,
                    360.,
                    1.,
                    visualizer.rotation
                )))
                .child(slider(range!(
                    "Rotation speed",
                    "°/s",
                    -180.,
                    180.,
                    1.,
                    visualizer.rotation_speed
                )))
            })
        };
        let audio = |d: Div| {
            d.child(self.choice(
                "Analyze",
                Mode::ALL,
                v.mode,
                |p, v| p.visualizer.mode = v,
                cx,
            ))
            .child(slider(range!(
                "Response time",
                " ms",
                0.,
                1000.,
                1.,
                visualizer.responsiveness_ms
            )))
            .child(slider(range!(
                "Sensitivity",
                "×",
                0.1,
                15.,
                0.1,
                visualizer.sensitivity
            )))
            .child(self.choice(
                "FFT size",
                visualizer::FFT_SIZES,
                v.fft_size,
                |p, v| p.visualizer.fft_size = v,
                cx,
            ))
            .when(v.mode == Mode::Spectrum, |d| d.child(self.frequencies(cx)))
        };
        let motion = |d: Div| {
            d.child(slider(range!(
                "Size pulse",
                "%",
                0.,
                100.,
                1.,
                visualizer.boom
            )))
            .child(slider(range!(
                "Bass impact",
                "%",
                0.,
                100.,
                1.,
                visualizer.bass_impact
            )))
            .child(slider(range!(
                "Beat highlight",
                "%",
                0.,
                100.,
                1.,
                visualizer.beat_impact
            )))
            .child(self.toggle_setting(
                "Respect reduced motion",
                v.respect_reduced_motion,
                |p, v| p.visualizer.respect_reduced_motion = v,
                cx,
            ))
        };
        let color = |d: Div| {
            d.child(self.choice(
                "Colors",
                ColorMode::ALL,
                v.color_mode,
                |p, v| p.visualizer.color_mode = v,
                cx,
            ))
            .when(v.color_mode == ColorMode::Custom, |d| {
                d.children([0, 1].map(|i| self.color_setting(i, cx)))
            })
            .child(slider(range!(
                "Opacity",
                "%",
                0.,
                100.,
                1.,
                visualizer.opacity
            )))
            .child(slider(range!("Glow", "%", 0., 100., 1., visualizer.glow)))
        };
        let performance = |d: Div| {
            d.child(self.choice(
                "Frame rate",
                visualizer::FRAME_RATES,
                v.max_fps,
                |p, v| p.visualizer.max_fps = v,
                cx,
            ))
            .when(curve, |d| {
                d.child(self.choice(
                    "Curve detail",
                    visualizer::RESOLUTIONS,
                    v.resolution,
                    |p, v| p.visualizer.resolution = v,
                    cx,
                ))
            })
        };
        col()
            .flex_shrink_0()
            .gap(r(8.))
            .child(self.group("Shape", cx, shape))
            .child(self.group("Position", cx, position))
            .child(self.group("Audio", cx, audio))
            .child(self.group("Motion", cx, motion))
            .child(self.group("Color", cx, color))
            .child(self.group("Performance", cx, performance))
    }

    fn frequencies(&self, cx: &Cx) -> Div {
        let v = &self.prefs.visualizer;
        let several = v.frequency_ranges.len() > 1;
        col()
            .flex_shrink_0()
            .child(self.choice(
                "Frequency scale",
                visualizer::FrequencyScale::ALL,
                v.frequency_scale,
                |p, v| p.visualizer.frequency_scale = v,
                cx,
            ))
            .children(v.frequency_ranges.iter().enumerate().map(|(index, range)| {
                let lowest = RangeControl {
                    name: "Lowest frequency",
                    unit: " Hz",
                    min: 20.,
                    max: range.max - 1.,
                    step: 1.,
                    index,
                    get: |p, i| p.visualizer.frequency_ranges[i].min,
                    set: |p, i, v| {
                        if let Some(range) = p.visualizer.frequency_ranges.get_mut(i) {
                            range.min = v
                        }
                    },
                };
                let highest = RangeControl {
                    name: "Highest frequency",
                    min: range.min + 1.,
                    max: 22050.,
                    get: |p, i| p.visualizer.frequency_ranges[i].max,
                    set: |p, i, v| {
                        if let Some(range) = p.visualizer.frequency_ranges.get_mut(i) {
                            range.max = v
                        }
                    },
                    ..lowest
                };
                col()
                    .flex_shrink_0()
                    .when(several, |d| {
                        let remove = icon(
                            ("remove-range", index),
                            "X",
                            14.,
                            "Remove this range",
                            cx,
                            move |s, _, cx| {
                                // The ranges after this one are about to change their index.
                                s.commit_edit(cx);
                                s.set(cx, |p| {
                                    let ranges = &mut p.visualizer.frequency_ranges;
                                    if ranges.len() > 1 && index < ranges.len() {
                                        ranges.remove(index);
                                    }
                                });
                            },
                        );
                        d.child(setting(
                            name(format!("Range {}", index + 1)).text_color(theme(cx).dim),
                            remove.size(r(28.)).mr(r(-7.)),
                        ))
                    })
                    .child(self.slider(lowest, cx))
                    .child(self.slider(highest, cx))
            }))
            .child(row().px(r(INSET)).py(r(6.)).child(small_action(
                "Add frequency range",
                cx,
                |s, _, cx| {
                    s.set(cx, |p| {
                        let ranges = &mut p.visualizer.frequency_ranges;
                        let last = ranges.last().map_or(0., |r| r.max);
                        let (min, max) = if last < 22049. {
                            (last + 1., (last + 5001.).min(22050.))
                        } else {
                            (20., 1000.)
                        };
                        ranges.push(visualizer::FrequencyRange { min, max });
                    })
                },
            )))
    }

    fn color_setting(&self, index: usize, cx: &Cx) -> Div {
        let popup = Popup::Color(index);
        let label = ["First color", "Second color"][index];
        let hex = color(&self.prefs.visualizer, index);
        let trigger = self
            .popup_button(("color", index), popup, cx)
            .aria_label(format!("{label}: {hex}"))
            .child(
                div()
                    .size(r(16.))
                    .rounded_full()
                    .bg(ColorDraft::new(index, hex).color()),
            )
            .child(hex.to_owned());
        setting(name(label), pill(trigger, self.popup == Some(popup), cx))
    }
    pub(in crate::app) fn start_color(&mut self, index: usize) {
        let hex = color(&self.prefs.visualizer, index);
        self.panel.color = Some(ColorDraft::new(index, hex));
    }
    pub(in crate::app) fn finish_color(&mut self, apply: bool, cx: &mut Cx) {
        if apply {
            self.commit_edit(cx);
        }
        if let Some(draft) = self.panel.color.take()
            && apply
        {
            self.set(cx, |p| draft.apply(&mut p.visualizer));
        }
        self.popup = None;
        self.panel.editing = None;
        cx.notify();
    }
    pub(in crate::app) fn adjust_color(&mut self, index: usize, channel: usize, f: f32) {
        let Some(draft) = self.panel.color.as_mut().filter(|v| v.index == index) else {
            return;
        };
        draft.hsv[channel] = if channel == 0 {
            (f * 359.).round() / 360.
        } else {
            (f * 100.).round() / 100.
        };
        let color: Rgba = draft.color().into();
        draft.hex = format!(
            "#{:02x}{:02x}{:02x}",
            (255. * color.r).round() as u8,
            (255. * color.g).round() as u8,
            (255. * color.b).round() as u8
        );
    }
    pub(in crate::app) fn color_menu(&self, index: usize, cx: &Cx) -> Div {
        let Some(draft) = self.panel.color.as_ref() else {
            return col();
        };
        let [hue, saturation, value] = draft.hsv;
        let blend = |a, b| gradient(90., hsv_color(a), hsv_color(b));
        let hues = (0..6).map(|i| {
            div().flex_1().h_full().bg(blend(
                [i as f32 / 6., 1., 1.],
                [(i + 1) as f32 / 6., 1., 1.],
            ))
        });
        let strips = [
            ("Hue", row().children(hues)),
            (
                "Saturation",
                div().bg(blend([hue, 0., value], [hue, 1., value])),
            ),
            (
                "Brightness",
                div().bg(blend([hue, saturation, 0.], [hue, saturation, 1.])),
            ),
        ];
        col()
            .p(r(8.))
            .gap(r(8.))
            .child(
                row()
                    .gap(r(8.))
                    .child(div().flex_1().h(r(32.)).rounded(r(8.)).bg(draft.color()))
                    .child(self.editable(
                        "edit-hex".into(),
                        "color",
                        draft.hex.clone(),
                        "",
                        Edit::Color(index),
                        cx,
                    )),
            )
            .children(strips.into_iter().enumerate().map(|(i, (label, strip))| {
                col().small().text_color(theme(cx).dim).child(label).child(
                    slider(
                        ("color-slider", i),
                        label,
                        draft.hsv[i],
                        strip,
                        cx,
                        move |b| Drag::Color(b, index, i),
                    )
                    .aria_numeric_value(draft.hsv[i] as f64)
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(1.),
                )
            }))
            .child(
                row()
                    .gap(r(8.))
                    .child(
                        small_action("Cancel", cx, |s, _, cx| s.finish_color(false, cx)).flex_1(),
                    )
                    .child(
                        small_action("Apply", cx, |s, _, cx| s.finish_color(true, cx))
                            .flex_1()
                            .map(|d| primary(d, cx)),
                    ),
            )
    }
}

fn color(v: &visualizer::Settings, index: usize) -> &str {
    if index == 0 { &v.color1 } else { &v.color2 }
}

pub(in crate::app) struct ColorDraft {
    index: usize,
    hsv: [f32; 3],
    hex: String,
}

impl ColorDraft {
    pub(super) fn new(index: usize, hex: &str) -> Self {
        let hsl: Hsla = rgb(u32::from_str_radix(&hex[1..], 16).unwrap_or_default()).into();
        let value = hsl.l + hsl.s * hsl.l.min(1. - hsl.l);
        let hsv = [
            hsl.h,
            if value == 0. {
                0.
            } else {
                2. * (1. - hsl.l / value)
            },
            value,
        ];
        Self {
            index,
            hsv,
            hex: hex.into(),
        }
    }
    fn color(&self) -> Hsla {
        hsv_color(self.hsv)
    }
    pub(in crate::app) fn apply(&self, v: &mut visualizer::Settings) {
        let color = if self.index == 0 {
            &mut v.color1
        } else {
            &mut v.color2
        };
        color.clone_from(&self.hex);
    }
}
fn hsv_color([h, s, v]: [f32; 3]) -> Hsla {
    let l = v * (1. - s / 2.);
    hsla(
        h,
        if l == 0. || l == 1. {
            0.
        } else {
            (v - l) / l.min(1. - l)
        },
        l,
        1.,
    )
}
