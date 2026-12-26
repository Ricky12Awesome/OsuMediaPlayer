//! The playback bar: the current song, the controls and the scrubber.
use super::*;

/// The diameter of the scrubber's thumb.
pub(super) const SCRUBBER: f32 = 10.;

impl Music {
    fn play_button(&self, cx: &Cx) -> Control {
        let t = theme(cx);
        let playing = self.playing;
        let name = if playing { "Pause" } else { "Play" };
        let n = 40.;
        let d = button("play", cx, |s, _, cx| {
            if s.current.is_some() {
                s.toggle(cx);
            }
        })
        .aria_label(name)
        .tooltip(hint(name))
        .size(r(n))
        .rounded_full();
        animate(d, false, move |d, f| {
            let scale = (1. + 0.05 * f.hover) * (1. - 0.04 * f.press);
            d.child(
                row()
                    .justify_center()
                    .flex_shrink_0()
                    .size(r(n * scale))
                    .rounded_full()
                    .bg(mix(t.accent, t.bright, f.hover))
                    .text_color(t.on_accent)
                    .when(!playing, |d| d.pl(r(2.)))
                    .child(glyph(if playing { "Pause" } else { "Play" }, 20.)),
            )
        })
        .disabled(self.current.is_none())
    }

    fn playback_buttons(&self, cx: &Cx) -> Div {
        let p = &self.prefs;
        let idle = self.current.is_none();
        // A phone-width row has just enough room for every control without gaps.
        let tight = self.width() < 430.;
        let fit = |d: Control| d.when(tight, |d| d.w(r(30.)));
        let shuffle = if p.shuffle {
            "Turn off shuffle"
        } else {
            "Turn on shuffle"
        };
        let (symbol, repeat) = match p.repeat {
            Repeat::Off => ("Repeat", "Repeat off"),
            Repeat::All => ("Repeat", "Repeat all"),
            Repeat::One => ("Repeat1", "Repeat one"),
        };
        row()
            .when(!tight, |d| d.gap(r(4.)))
            .flex_shrink_0()
            .justify_center()
            .child(fit(toggled(
                icon("shuffle", "Shuffle", 16., shuffle, cx, |s, _, cx| {
                    s.prefs.shuffle = !s.prefs.shuffle;
                    s.changed(cx);
                }),
                p.shuffle,
                cx,
            )))
            .child(
                icon(
                    "previous",
                    "SkipBack",
                    19.,
                    "Previous song",
                    cx,
                    |s, _, cx| s.step(true, false, cx),
                )
                .disabled(idle),
            )
            .child(self.play_button(cx).mx(r(if tight { 2. } else { 4. })))
            .child(fit(icon(
                "next",
                "SkipForward",
                19.,
                "Next song",
                cx,
                |s, _, cx| s.step(false, false, cx),
            )
            .disabled(idle)))
            .child(fit(toggled(
                icon("repeat", symbol, 16., repeat, cx, |s, _, cx| {
                    s.prefs.repeat = s.prefs.repeat.next();
                    s.changed(cx);
                }),
                p.repeat != Repeat::Off,
                cx,
            )))
    }

    fn volume(&self, width: f32, cx: &Cx) -> Div {
        let p = &self.prefs;
        let volume = if p.muted { 0. } else { p.volume as f32 };
        let symbol = if volume == 0. {
            "VolumeX"
        } else if volume < 0.5 {
            "Volume1"
        } else {
            "Volume2"
        };
        let label = if p.muted { "Unmute" } else { "Mute" };
        row()
            .flex_shrink_0()
            .child(
                icon("mute", symbol, 17., label, cx, |s, _, cx| {
                    s.prefs.muted = !s.prefs.muted;
                    s.apply_volume();
                    s.changed(cx);
                })
                .when(self.narrow(), |d| d.w(r(28.))),
            )
            .child(
                slider(
                    "volume",
                    "Volume",
                    volume,
                    track(volume, cx),
                    cx,
                    Drag::Volume,
                )
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(1.)
                .aria_numeric_value(volume as f64)
                .w(r(width)),
            )
    }

    fn queue_button(&self, cx: &Cx) -> Control {
        let t = theme(cx);
        icon("queue", "ListMusic", 17., "Up next", cx, |s, w, cx| {
            s.show_popup(Popup::Queue, w, cx)
        })
        .relative()
        .when(!self.queue.pending.is_empty(), |d| {
            d.child(
                div()
                    .absolute()
                    .right(r(-1.))
                    .top(r(-1.))
                    .bg(t.accent)
                    .text_color(t.on_accent)
                    .rounded_full()
                    .text_size(r(10.))
                    .line_height(r(15.))
                    .font_weight(FontWeight::BOLD)
                    .min_w(r(15.))
                    .px(r(3.))
                    .text_center()
                    .child(count(self.queue.pending.len())),
            )
        })
    }
    fn settings_button(&self, cx: &Cx) -> Control {
        let open = self.prefs.settings_open;
        let label = if open {
            "Hide settings"
        } else {
            "Show settings"
        };
        toggled(
            icon("settings", "Settings2", 17., label, cx, |s, _, cx| {
                s.prefs.settings_open = !s.prefs.settings_open;
                s.changed(cx);
            }),
            open,
            cx,
        )
    }
    fn list_button(&self, cx: &Cx) -> Control {
        let shown = self.list_shown();
        let symbol = match (self.prefs.list_left, shown) {
            (true, false) => "PanelLeftOpen",
            (true, true) => "PanelLeftClose",
            (false, false) => "PanelRightOpen",
            (false, true) => "PanelRightClose",
        };
        let label = if shown {
            "Hide song list"
        } else {
            "Show song list"
        };
        icon("sidebar", symbol, 17., label, cx, |s, _, cx| {
            s.toggle_list();
            s.changed(cx);
        })
    }
    fn fullscreen_button(&self, cx: &Cx) -> Control {
        let (symbol, label) = if self.fullscreen {
            ("Minimize2", "Exit fullscreen (Esc)")
        } else {
            ("Maximize2", "Fullscreen (F11)")
        };
        icon("fullscreen", symbol, 17., label, cx, |_, w, _| {
            w.toggle_fullscreen()
        })
    }

    fn scrubber(&self, cx: &Cx) -> Stateful<Div> {
        let t = theme(cx);
        let scrubbing = matches!(self.drag, Some(Drag::Seek));
        let fraction = if self.duration > 0. {
            (self.position / self.duration).clamp(0., 1.) as f32
        } else {
            0.
        };
        let progress = self.preview.filter(|_| scrubbing).unwrap_or(fraction);
        let hot = self.motion.tooltip;
        let width = self.width();
        located(row().id("seek"))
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
                    .h(r(3. + 2. * hot))
                    .w_full()
                    .bg(t.track)
                    .when(hot > 0. && !scrubbing, |d| {
                        d.child(
                            div()
                                .absolute()
                                .h_full()
                                .w(relative(self.motion.last_preview))
                                .bg(t.hover.opacity(hot)),
                        )
                    })
                    .child(div().relative().h_full().w(relative(progress)).bg(t.accent)),
            )
            .child(
                div()
                    .absolute()
                    .left(r((width - SCRUBBER) * progress))
                    .rounded_full()
                    .size(r(SCRUBBER))
                    .opacity(hot)
                    .bg(white())
                    .shadow_sm(),
            )
            .when(hot > 0., |d| {
                let at = self.motion.last_preview;
                let w = 64.;
                d.child(
                    div()
                        .absolute()
                        .bottom(r(14. + 4. * hot))
                        .left(r((at * width - w / 2.).clamp(4., (width - w - 4.).max(4.))))
                        .w(r(w))
                        .py(r(4.))
                        .rounded(r(7.))
                        .bg(t.raised)
                        .border_1()
                        .border_color(t.border)
                        .shadow_md()
                        .opacity(hot)
                        .small()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_center()
                        .child(duration(at as f64 * self.duration)),
                )
            })
    }

    fn now_playing(&mut self, cx: &mut Cx) -> Div {
        let t = theme(cx);
        let art = self.thumb(self.current, 44., false, cx);
        let (title, artist) = self
            .song()
            .map_or(("Nothing playing", "Pick a song to start"), |s| {
                (self.prefs.title(s), self.prefs.artist(s))
            });
        row()
            .gap(r(12.))
            .min_w_0()
            .child(art)
            .child(
                col()
                    .child(
                        div()
                            .id("playing-title")
                            .tooltip(hint(title.to_owned()))
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .id("playing-artist")
                            .tooltip(hint(artist.to_owned()))
                            .truncate()
                            .small()
                            .text_color(t.dim)
                            .child(artist.to_owned()),
                    ),
            )
            .when(self.current.is_some(), |d| {
                d.child(self.heart(self.current, cx))
            })
    }

    pub(super) fn transport(&mut self, cx: &mut Cx) -> Div {
        let t = theme(cx);
        let song = self.now_playing(cx);
        let idle = self.current.is_none();
        // Hidden, not removed, so that the wide layout's buttons never shift.
        let time = |seconds: f64| {
            div()
                .flex_shrink_0()
                .small()
                .text_color(t.dim)
                .when(idle, |d| d.invisible())
                .child(duration(seconds))
        };
        let bar = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .h(r(self.transport_height()))
            .w_full()
            .bg(t.panel)
            .px(r(self.gutter()));
        let bar = if self.narrow() {
            let side = || row().flex_1().min_w_0();
            bar.flex_col()
                .justify_center()
                .gap(r(8.))
                .child(
                    row()
                        .w_full()
                        .gap(r(8.))
                        .child(song.flex_1())
                        .when(!idle, |d| {
                            d.child(time(self.position))
                                .child(div().small().text_color(t.faint).child("/"))
                                .child(time(self.duration))
                        }),
                )
                .child(
                    row()
                        .w_full()
                        .child(side().child(self.volume(44., cx)))
                        .child(self.playback_buttons(cx))
                        .child(
                            side().justify_end().children(
                                [
                                    self.queue_button(cx),
                                    self.settings_button(cx),
                                    self.fullscreen_button(cx),
                                ]
                                .map(|d| d.w(r(28.))),
                            ),
                        ),
                )
        } else {
            let roomy = self.width() >= 920.;
            let controls = row()
                .gap(r(10.))
                .when(roomy, |d| {
                    d.child(time(self.position).w(r(48.)).text_right())
                })
                .child(self.playback_buttons(cx))
                .when(roomy, |d| d.child(time(self.duration).w(r(48.))));
            let extras = row()
                .gap(r(2.))
                .child(self.queue_button(cx))
                .when(roomy, |d| {
                    d.child(icon(
                        "shortcuts",
                        "Keyboard",
                        17.,
                        "Keyboard shortcuts (?)",
                        cx,
                        |s, w, cx| s.show_popup(Popup::Shortcuts, w, cx),
                    ))
                })
                .child(self.settings_button(cx))
                .child(self.list_button(cx))
                .child(self.volume(if roomy { 84. } else { 56. }, cx))
                .child(self.fullscreen_button(cx));
            // Equal sides keep the middle centered whatever the title's length.
            let side = || row().flex_1().min_w_0();
            let (first, middle) = if self.prefs.controls_left {
                (side().child(controls), song)
            } else {
                (side().child(song), controls)
            };
            bar.items_center()
                .gap(r(16.))
                .child(first)
                .child(middle)
                .child(side().justify_end().child(extras))
        };
        bar.child(self.scrubber(cx))
    }
}
