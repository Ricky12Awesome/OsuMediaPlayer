use super::*;
fn toggle_icon(icon: Control, active: bool, t: Theme) -> Control {
    icon.colors(active, move |mut d, f| {
        let normal = d.text_style().color.unwrap_or(white());
        d.text_color(mix(normal, mix(t.accent, t.pale, f.hover), f.selected))
            .bg(mix(
                white().opacity(0.035 * f.hover),
                t.accent.opacity(0.09 + 0.07 * f.hover),
                f.selected,
            ))
    })
}

impl Music {
    fn play_button(&self, cx: &Cx) -> Control {
        let t = self.theme();
        let disabled = self.current.is_none();
        let (diameter, n) = if self.small() { (34., 18.) } else { (39., 21.) };
        let playing = self.playing;
        let name = if playing { "Pause" } else { "Play" };
        let d = button("play", cx, |s, _, cx| {
            if s.current.is_some() {
                s.toggle(cx);
            }
        })
        .aria_label(name)
        .tooltip(hint(name))
        .size(r(diameter))
        .rounded_full();
        animate(d, false, move |d, f| {
            let hover = f.hover;
            let scale = (1. + 0.05 * hover) * (1. - 0.04 * f.press);
            d.child(
                row()
                    .justify_center()
                    .flex_shrink_0()
                    .size(r(diameter * scale))
                    .rounded_full()
                    .bg(mix(t.accent, t.bright, hover))
                    .text_color(white())
                    .when(!playing, |d| d.pl(r(2.)))
                    .shadow(vec![BoxShadow {
                        inset: false,
                        color: t.accent.opacity(0.4 - 0.17 * hover),
                        offset: point(px(0.), px(3.)),
                        blur_radius: px(10. + 2.5 * hover),
                        spread_radius: px(0.),
                    }])
                    .child(
                        svg()
                            .path(if playing { "Pause.svg" } else { "Play.svg" })
                            .size(r(n))
                            .text_color(white())
                            .with_transformation(Transformation::scale(size(scale, scale))),
                    ),
            )
        })
        .disabled(disabled)
    }

    fn playback_buttons(&self, cx: &Cx) -> Div {
        let t = self.theme();
        let p = &self.prefs;
        let tiny = self.small();
        let n = if tiny { 22. } else { 25. };
        let skip = if tiny { 17. } else { 20. };
        let disabled = self.current.is_none();
        row()
            .gap(r(if self.width() <= 400. {
                5.
            } else if tiny {
                8.
            } else {
                12.
            }))
            .flex_shrink_0()
            .justify_center()
            .child(
                labelled_icon(
                    "shuffle",
                    "Shuffle",
                    if p.shuffle {
                        "Turn off shuffle"
                    } else {
                        "Turn on shuffle"
                    },
                    17.,
                    cx,
                    |s, _, cx| {
                        s.prefs.shuffle = !s.prefs.shuffle;
                        s.changed(cx);
                    },
                )
                .w(r(n))
                .h(r(if tiny { 24. } else { 27. }))
                .map(|d| toggle_icon(d, p.shuffle, t)),
            )
            .child(
                icon("previous", "SkipBack", skip, cx, |s, _, cx| {
                    s.step(true, false, cx)
                })
                .w(r(n))
                .h(r(if tiny { 24. } else { 27. }))
                .text_color(rgb(0xcabbce))
                .disabled(disabled),
            )
            .child(self.play_button(cx))
            .child(
                icon("next", "SkipForward", skip, cx, |s, _, cx| {
                    s.step(false, false, cx)
                })
                .w(r(n))
                .h(r(if tiny { 24. } else { 27. }))
                .text_color(rgb(0xcabbce))
                .disabled(disabled),
            )
            .child(
                labelled_icon(
                    "repeat",
                    if p.repeat == "one" {
                        "Repeat1"
                    } else {
                        "Repeat"
                    },
                    match p.repeat.as_str() {
                        "one" => "Repeat one",
                        "all" => "Repeat all",
                        _ => "Repeat off",
                    },
                    17.,
                    cx,
                    |s, _, cx| {
                        s.prefs.repeat = match s.prefs.repeat.as_str() {
                            "off" => "all",
                            "all" => "one",
                            _ => "off",
                        }
                        .into();
                        s.changed(cx);
                    },
                )
                .w(r(n))
                .h(r(if tiny { 24. } else { 27. }))
                .map(|d| toggle_icon(d, p.repeat != "off", t)),
            )
    }
    fn extras(&self, cx: &Cx) -> Div {
        let t = self.theme();
        let p = &self.prefs;
        let tiny = self.small();
        let n = if tiny { 23. } else { 31. };
        let icon_size = if tiny { 14. } else { 17. };
        let list_icon = match (p.list_left, p.sidebar_hidden) {
            (true, true) => "PanelLeftOpen",
            (true, false) => "PanelLeftClose",
            (false, true) => "PanelRightOpen",
            _ => "PanelRightClose",
        };
        let volume = if p.muted { 0. } else { p.volume as f32 };
        let bounds = Rc::new(Cell::default());
        let volume_width = if self.width() <= 850. {
            42.
        } else if self.width() <= 1100. {
            58.
        } else {
            76.
        };
        row()
            .justify_end()
            .gap(r(if tiny { 3. } else { 7. }))
            .min_w_0()
            .child(
                icon("queue", "ListMusic", icon_size, cx, |s, w, cx| {
                    s.show_popup(Popup::Queue, w, cx)
                })
                .size(r(n))
                .relative()
                .when(!self.queue.pending.is_empty(), |s| {
                    s.child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bg(t.accent)
                            .text_color(white())
                            .rounded_full()
                            .text_size(r(10.))
                            .line_height(r(14.))
                            .min_w(r(14.))
                            .text_center()
                            .child(count(self.queue.pending.len())),
                    )
                }),
            )
            .child(
                icon("shortcuts", "Keyboard", icon_size, cx, |s, w, cx| {
                    s.show_popup(Popup::Shortcuts, w, cx)
                })
                .w(r(n))
                .h(r(if tiny { 24. } else { 31. })),
            )
            .child(
                labelled_icon(
                    "settings",
                    "Settings2",
                    if p.settings_open {
                        "Hide settings"
                    } else {
                        "Show settings"
                    },
                    icon_size,
                    cx,
                    |s, _, cx| {
                        s.prefs.settings_open = !s.prefs.settings_open;
                        s.changed(cx);
                    },
                )
                .size(r(n))
                .map(|d| toggle_icon(d, p.settings_open, t)),
            )
            .when(!tiny, |d| {
                d.child(
                    icon("sidebar", list_icon, icon_size + 2., cx, |s, _, cx| {
                        s.prefs.sidebar_hidden = !s.prefs.sidebar_hidden;
                        s.changed(cx);
                    })
                    .size(r(n))
                    .map(|d| toggle_icon(d, !p.sidebar_hidden, t)),
                )
            })
            .child(
                icon(
                    "mute",
                    if volume == 0. {
                        "VolumeX"
                    } else if volume < 0.5 {
                        "Volume1"
                    } else {
                        "Volume2"
                    },
                    icon_size + 2.,
                    cx,
                    |s, _, cx| {
                        s.prefs.muted = !s.prefs.muted;
                        s.apply_volume();
                        s.changed(cx);
                    },
                )
                .w(r(n))
                .h(r(if tiny { 24. } else { 31. })),
            )
            .child(
                row()
                    .id("volume")
                    .role(Role::Slider)
                    .aria_label("Volume")
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(1.)
                    .aria_numeric_value(volume as f64)
                    .relative()
                    .h(r(22.))
                    .w(r(volume_width))
                    .min_w(r(32.))
                    .cursor_pointer()
                    .child(read_bounds(bounds.clone()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.drag = Some(Drag::Volume(bounds.get()));
                            s.pointer(e.position, cx);
                        }),
                    )
                    .child(
                        div().w_full().bg(t.range).h(r(3.)).rounded_full().child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(volume))
                                .bg(t.accent),
                        ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(volume))
                            .ml(r(-6. * volume))
                            .size(r(6.))
                            .rounded_full()
                            .bg(t.pale),
                    ),
            )
            .child(
                icon(
                    "fullscreen",
                    if self.fullscreen {
                        "Minimize2"
                    } else {
                        "Maximize2"
                    },
                    icon_size + 2.,
                    cx,
                    |_, w, _| w.toggle_fullscreen(),
                )
                .w(r(n))
                .h(r(if tiny { 24. } else { 31. })),
            )
    }
    fn scrubber(&self, cx: &Cx) -> Stateful<Div> {
        let t = self.theme();
        let scrubbing = matches!(self.drag, Some(Drag::Seek));
        let fraction = if self.duration > 0. {
            (self.position / self.duration).clamp(0., 1.) as f32
        } else {
            0.
        };
        let progress = if scrubbing {
            self.preview.unwrap_or(fraction)
        } else {
            fraction
        };
        let tooltip = |position: f32, width: f32, label: String| {
            div()
                .absolute()
                .bottom(r(11. + 4. * self.motion.tooltip))
                .opacity(self.motion.tooltip)
                .left(r((position * self.width() - width * 0.5)
                    .clamp(0., (self.width() - width).max(0.))))
                .w(r(width))
                .text_center()
                .text_size(r(18.))
                .line_height(r(18.))
                .py(r(4.))
                .rounded(r(5.))
                .bg(t.muted)
                .border_1()
                .border_color(t.border)
                .text_color(rgb(0xead9e8))
                .child(label)
        };
        row()
            .id("seek")
            .role(Role::Slider)
            .aria_label("Seek")
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(self.duration)
            .aria_numeric_value(progress as f64 * self.duration)
            .absolute()
            .left_0()
            .right_0()
            .top(r(-8.))
            .h(r(16.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    if s.current.is_some() {
                        s.drag = Some(Drag::Seek);
                        s.pointer(e.position, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if s.drag.is_none() && s.current.is_some() {
                    s.preview = Some((e.position.x / s.viewport.width).clamp(0., 1.));
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|s, hover: &bool, _, cx| {
                if !*hover && s.drag.is_none() {
                    s.preview = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .rounded_full()
                    .h(r(3.))
                    .w_full()
                    .bg(t.range)
                    .child(
                        div()
                            .rounded_full()
                            .h_full()
                            .bg(t.accent)
                            .w(relative(progress)),
                    )
                    .when_some(self.preview, |d, f| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(relative(f.min(progress)))
                                .w(relative((progress - f).abs()))
                                .h_full()
                                .bg(t.pale),
                        )
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(r((self.width() - 8.) * progress))
                    .rounded_full()
                    .size(r(8.))
                    .bg(white())
                    .shadow(vec![BoxShadow {
                        inset: false,
                        color: t.accent.opacity(0.25),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(4.),
                        spread_radius: px(0.),
                    }]),
            )
            .when(self.motion.tooltip > 0., |d| {
                let f = self.motion.last_preview;
                d.child(tooltip(
                    progress,
                    144.,
                    format!(
                        "{} / {}",
                        duration(progress as f64 * self.duration),
                        duration(self.duration)
                    ),
                ))
                .when(!scrubbing, |d| {
                    d.child(tooltip(f, 80., duration(f as f64 * self.duration)))
                })
            })
    }
    pub(super) fn transport_height(&self) -> f32 {
        if self.width() <= 520. {
            120.
        } else if self.small() {
            70.
        } else if self.height() <= 760. {
            68.
        } else if self.width() >= 1550. {
            76.
        } else {
            72.
        }
    }
    pub(super) fn transport(&mut self, cx: &mut Cx) -> Div {
        let t = self.theme();
        let narrow = self.width() <= 520.;
        let height = self.transport_height();
        let art = self.thumb(self.current, 38., false, cx);
        let (title, artist) = self
            .song()
            .map(|s| (self.prefs.title(s), self.prefs.artist(s)))
            .unwrap_or(("Your song starts here", "Pick a song and press play"));
        let left = self.prefs.controls_left;
        let song = row()
            .gap(r(8.))
            .min_w_0()
            .when(!narrow, |d| d.overflow_hidden())
            .when(left && !narrow, |s| s.justify_center())
            .child(art)
            .child(
                col()
                    .gap(r(3.))
                    .when(left, |s| s.text_center())
                    .child(
                        div()
                            .id("playing-title")
                            .tooltip(hint(title.to_owned()))
                            .truncate()
                            .text_color(rgb(0xe6d9eb))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .id("playing-artist")
                            .tooltip(hint(artist.to_owned()))
                            .truncate()
                            .text_color(rgb(0x9f8aab))
                            .child(artist.to_owned()),
                    ),
            )
            .child(self.heart(self.current, true, cx));
        let controls = self.playback_buttons(cx);
        let extras = self.extras(cx);
        let compact = self.width() <= 850.;
        let mut bar = row()
            .relative()
            .h(r(height))
            .flex_shrink_0()
            .w_full()
            .bg(t.transport)
            .border_t_1()
            .border_color(t.border)
            .px(r(if compact { 12. } else { 24. }))
            .pb(px(1.)) // Balance the top border.
            .gap(r(if compact { 8. } else { 24. }));
        if narrow {
            bar = bar
                .flex_col()
                .justify_center()
                .gap_0()
                .px(r(if self.width() <= 400. { 13. } else { 12. }))
                .child(song.w_full().h(r(34.)).flex_shrink_0())
                .child(controls.h(r(34.)).when(left, |d| d.self_start().ml(r(30.))))
                .child(extras.h(r(34.)).self_end());
        } else if left {
            bar = bar
                .child(row().flex_1().min_w_0().child(controls))
                .child(row().flex_1().min_w_0().justify_center().child(song))
                .child(
                    row()
                        .flex_1()
                        .min_w(r(if self.small() { 196. } else { 266. }))
                        .justify_end()
                        .child(extras),
                );
        } else {
            // Give both sides equal space, regardless of the title or toolbar width.
            bar = bar
                .child(row().flex_1().min_w_0().child(song))
                .child(controls)
                .child(row().flex_1().min_w_0().justify_end().child(extras));
        }
        bar.child(self.scrubber(cx))
    }
}
