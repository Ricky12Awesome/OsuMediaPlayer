use super::*;

impl Music {
    pub(super) fn visual_settings(&self, cx: &Cx) -> Div {
        let v = &self.prefs.visualizer;
        let mut panel = col().pt(r(12.)).gap(r(17.)).flex_shrink_0().child(
            col()
                .child(label("AUDIO VISUALIZER", "AudioLines", cx))
                .child(self.switch(
                    "Enable visualizer",
                    v.enabled,
                    |p, v| p.visualizer.enabled = v,
                    cx,
                ))
                .child(
                    div()
                        .text_color(theme(cx).dim)
                        .mt(r(5.))
                        .child(if v.enabled {
                            "Ready · GPUI"
                        } else {
                            "Visualizer is off"
                        }),
                ),
        );
        let line = v.style.is_line();
        macro_rules! slider {
            ($name:literal,$unit:literal,$field:ident,$min:expr,$max:expr,$step:expr) => {
                self.slider(
                    concat!($name, $unit),
                    v.$field as f32,
                    RangeControl {
                        min: $min,
                        max: $max,
                        step: $step,
                        index: 0,
                        set: |p, _, v| p.visualizer.$field = v as _,
                    },
                    cx,
                )
            };
        }
        for name in ["Shape", "Audio", "Motion", "Color", "Performance"] {
            let expanded = self.panel.expanded.contains(name);
            let mut group = col()
                .flex_shrink_0()
                .pt(r(14.))
                .border_t_1()
                .border_color(self.theme().border)
                .child(
                    button(name, cx, move |s, _, _| {
                        if !s.panel.expanded.remove(name) {
                            s.panel.expanded.insert(name);
                        }
                    })
                    .justify_start()
                    .gap(r(7.))
                    .h(r(24.))
                    .map(|d| {
                        let t = theme(cx);
                        let title = label(name, "", cx);
                        animate(d, false, move |d, f| {
                            let color = mix(t.dim, t.text, f.hover);
                            d.text_color(color)
                                .child(glyph(if expanded { "Minus" } else { "Plus" }, 16.))
                                .child(title.text_color(color))
                        })
                    }),
                );
            if expanded {
                group = match name {
                    "Shape" => group
                        .child(self.picker(
                            "Visualizer style",
                            visualizer::Style::ALL,
                            v.style,
                            |p, v| p.visualizer.style = v,
                            cx,
                        ))
                        .when(line, |d| {
                            d.child(self.picker(
                                "Line placement",
                                visualizer::LinePosition::ALL,
                                v.line_position,
                                |p, v| p.visualizer.line_position = v,
                                cx,
                            ))
                            .child(slider!(
                                "Line padding",
                                " (%)",
                                line_padding,
                                0.,
                                40.,
                                1.
                            ))
                        })
                        .child(slider!("Bars / bumps", "", bar_count, 8., 256., 1.))
                        .child(slider!("Bar width", " (%)", bar_width, 10., 100., 1.))
                        .child(slider!("Bar length", " (%)", bar_length, 0., 100., 1.))
                        .child(slider!("Gap", " (px)", gap, 0., 40., 0.5))
                        .child(slider!(
                            "Center offset",
                            " (%)",
                            center_offset,
                            0.,
                            100.,
                            1.
                        ))
                        .when(!line, |d| {
                            d.child(slider!("Radius", " (%)", radius, 1., 45., 1.))
                        })
                        .child(slider!(
                            "Stroke thickness",
                            " (px)",
                            line_thickness,
                            0.5,
                            12.,
                            0.5
                        ))
                        .child(slider!("Overall size", " (%)", scale, 25., 150., 1.))
                        .child(slider!(
                            "Horizontal position",
                            " (%)",
                            position_x,
                            0.,
                            100.,
                            1.
                        ))
                        .child(slider!(
                            "Vertical position",
                            " (%)",
                            position_y,
                            0.,
                            100.,
                            1.
                        ))
                        .when(!line, |d| {
                            d.child(slider!("Starting angle", " (°)", rotation, 0., 360., 1.))
                                .child(slider!(
                                    "Rotation speed",
                                    " (°/s)",
                                    rotation_speed,
                                    -180.,
                                    180.,
                                    1.
                                ))
                        })
                        .child(self.switch(
                            "Mirror frequency layout",
                            v.mirror,
                            |p, b| p.visualizer.mirror = b,
                            cx,
                        ))
                        .child(self.switch(
                            "Reverse frequency order",
                            v.reverse,
                            |p, b| p.visualizer.reverse = b,
                            cx,
                        )),
                    "Audio" => group
                        .child(self.picker(
                            "Analysis mode",
                            visualizer::Mode::ALL,
                            v.mode,
                            |p, v| p.visualizer.mode = v,
                            cx,
                        ))
                        .child(slider!(
                            "Response time",
                            " (ms)",
                            responsiveness_ms,
                            0.,
                            1000.,
                            1.
                        ))
                        .child(slider!("Sensitivity", " (×)", sensitivity, 0.1, 15., 0.1))
                        .child(self.picker(
                            "FFT size",
                            visualizer::FFT_SIZES,
                            v.fft_size,
                            |p, v| p.visualizer.fft_size = v,
                            cx,
                        ))
                        .when(v.mode == visualizer::Mode::Spectrum, |d| {
                            d.child(self.picker(
                                "Frequency spacing",
                                visualizer::FrequencyScale::ALL,
                                v.frequency_scale,
                                |p, v| p.visualizer.frequency_scale = v,
                                cx,
                            ))
                            .child(label("Frequency ranges (Hz)", "", cx).mt(r(15.)))
                            .children(v.frequency_ranges.iter().enumerate().map(
                                |(index, range)| {
                                    col()
                                        .id(("frequency-range", index))
                                        .flex_shrink_0()
                                        .mt(r(8.))
                                        .p(r(8.))
                                        .border_1()
                                        .border_color(self.theme().border)
                                        .rounded(r(7.))
                                        .child(
                                            field(format!("Range {}", index + 1), cx).mt_0().child(
                                                (action("Remove", "", cx, move |s, _, cx| {
                                                    let ranges =
                                                        &mut s.prefs.visualizer.frequency_ranges;
                                                    if ranges.len() > 1 {
                                                        ranges.remove(index);
                                                        s.changed(cx);
                                                    }
                                                }))
                                                .min_h(r(40.))
                                                .disabled(v.frequency_ranges.len() == 1),
                                            ),
                                        )
                                        .child(self.slider(
                                            "Lowest frequency",
                                            range.min,
                                            RangeControl {
                                                min: 20.,
                                                max: range.max - 1.,
                                                step: 1.,
                                                index,
                                                set: |p, i, v| {
                                                    if let Some(range) =
                                                        p.visualizer.frequency_ranges.get_mut(i)
                                                    {
                                                        range.min = v
                                                    }
                                                },
                                            },
                                            cx,
                                        ))
                                        .child(self.slider(
                                            "Highest frequency",
                                            range.max,
                                            RangeControl {
                                                min: range.min + 1.,
                                                max: 22050.,
                                                step: 1.,
                                                index,
                                                set: |p, i, v| {
                                                    if let Some(range) =
                                                        p.visualizer.frequency_ranges.get_mut(i)
                                                    {
                                                        range.max = v
                                                    }
                                                },
                                            },
                                            cx,
                                        ))
                                },
                            ))
                            .child(
                                action("Add frequency range", "Plus", cx, |s, _, cx| {
                                    let ranges = &mut s.prefs.visualizer.frequency_ranges;
                                    let min = ranges
                                        .last()
                                        .filter(|r| r.max < 22049.)
                                        .map_or(20., |r| r.max + 1.);
                                    ranges.push(visualizer::FrequencyRange {
                                        min,
                                        max: if min == 20. {
                                            1000.
                                        } else {
                                            (min + 5000.).min(22050.)
                                        },
                                    });
                                    s.changed(cx);
                                })
                                .mt(r(8.)),
                            )
                        }),
                    "Motion" => group
                        .child(slider!("Boom / size pulse", " (%)", boom, 0., 100., 1.))
                        .child(slider!("Bass impact", " (%)", bass_impact, 0., 100., 1.))
                        .child(slider!("Beat highlight", " (%)", beat_impact, 0., 100., 1.))
                        .child(slider!("Glow", " (%)", glow, 0., 100., 1.)),
                    "Color" => group
                        .child(self.picker(
                            "Visualizer colors",
                            visualizer::ColorMode::ALL,
                            v.color_mode,
                            |p, v| p.visualizer.color_mode = v,
                            cx,
                        ))
                        .when(v.color_mode == visualizer::ColorMode::Custom, |d| {
                            d.children([&v.color1, &v.color2].into_iter().enumerate().map(
                                |(i, color)| {
                                    let popup = Popup::Color(i);
                                    let color = u32::from_str_radix(&color[1..], 16);
                                    field(format!("Color {}", i + 1), cx).child(
                                        // As wide as the number fields it lines up with.
                                        self.popup_button(("color", i), popup, cx)
                                            .w(r(82.))
                                            .px(r(5.))
                                            .justify_between()
                                            .child(swatch(rgb(color.unwrap_or_default()).into()))
                                            .map(|d| {
                                                popup_trigger(
                                                    d,
                                                    self.popup == Some(popup),
                                                    self.theme(),
                                                )
                                            }),
                                    )
                                },
                            ))
                        })
                        .child(slider!("Opacity", " (%)", opacity, 0., 100., 1.)),
                    _ => group
                        .child(self.picker(
                            "Frame rate",
                            visualizer::FRAME_RATES,
                            v.max_fps,
                            |p, v| p.visualizer.max_fps = v,
                            cx,
                        ))
                        .child(self.picker(
                            "Render resolution",
                            visualizer::RESOLUTIONS,
                            v.resolution,
                            |p, v| p.visualizer.resolution = v,
                            cx,
                        ))
                        .child(self.switch(
                            "Respect reduced motion",
                            v.respect_reduced_motion,
                            |p, b| p.visualizer.respect_reduced_motion = b,
                            cx,
                        )),
                };
            }
            panel = panel.child(group);
        }
        panel
            .child(action(
                "Restore visualizer defaults",
                "RefreshCw",
                cx,
                |s, _, cx| {
                    s.prefs.visualizer = visualizer::Settings {
                        enabled: s.prefs.visualizer.enabled,
                        ..Default::default()
                    };
                    s.changed(cx);
                },
            ))
            .child(
                col()
                    .child(label("IMPORT & EXPORT", "", cx))
                    .child(self.transfer(true, cx)),
            )
    }
    pub(in crate::app) fn start_color(&mut self, index: usize) {
        let v = &self.prefs.visualizer;
        self.panel.color = Some(ColorDraft::new(
            index,
            if index == 0 { &v.color1 } else { &v.color2 },
        ));
    }
    pub(in crate::app) fn finish_color(&mut self, apply: bool, cx: &mut Cx) {
        if apply {
            self.commit_edit(cx);
        }
        if let Some(draft) = self.panel.color.take()
            && apply
        {
            draft.apply(&mut self.prefs.visualizer);
            self.changed(cx);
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
        let hsv = draft.hsv;
        let t = self.theme();
        col()
            .p(r(8.))
            .gap(r(12.))
            .child(
                field(format!("Color {}", index + 1), cx)
                    .mt_0()
                    .child(swatch(draft.color())),
            )
            .children(
                ["Hue", "Saturation", "Brightness"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, key)| {
                        let hue = hsla(hsv[0], 1., 0.5, 1.);
                        let strip = if i == 0 {
                            row().children((0..6).map(|j| {
                                div().flex_1().h_full().bg(gradient(
                                    90.,
                                    hsla(j as f32 / 6., 1., 0.7, 1.),
                                    hsla((j + 1) as f32 / 6., 1., 0.7, 1.),
                                ))
                            }))
                        } else if i == 1 {
                            div().bg(gradient(90., rgb(0x808080).into(), hue))
                        } else {
                            div().bg(gradient(90., black(), hsv_color([hsv[0], hsv[1], 1.])))
                        };
                        col()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(key)
                            .child(
                                slider(("color-slider", i), key, hsv[i], strip, cx, move |b| {
                                    Drag::Color(b, index, i)
                                })
                                .aria_numeric_value(hsv[i] as f64)
                                .aria_min_numeric_value(0.)
                                .aria_max_numeric_value(1.),
                            )
                    }),
            )
            .child(field("Hex color", cx).mt_0().child(self.editable(
                "edit-hex".into(),
                draft.hex.clone(),
                Edit::Color(index),
                cx,
            )))
            .child(
                row()
                    .gap(r(8.))
                    .child(action("Cancel", "", cx, |s, _, cx| {
                        s.finish_color(false, cx)
                    }))
                    .child(
                        action("Apply", "", cx, |s, _, cx| s.finish_color(true, cx))
                            .map(|d| primary(d, cx)),
                    ),
            )
    }
}

fn swatch(color: Hsla) -> Div {
    div()
        .w(r(44.))
        .h(r(28.))
        .border_1()
        .border_color(rgba(0xffffff55))
        .rounded(r(4.))
        .bg(color)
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
