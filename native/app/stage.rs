use super::*;

fn grain() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let tile = artwork::grain();
            let mut y = bounds.top();
            while y < bounds.bottom() {
                let mut x = bounds.left();
                while x < bounds.right() {
                    let cell = Bounds::new(point(x, y), size(px(250.), px(250.)));
                    let _ = window.paint_image(
                        bounds,
                        cell,
                        Default::default(),
                        tile.clone(),
                        0,
                        false,
                    );
                    x += px(250.);
                }
                y += px(250.);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

impl Music {
    pub(super) fn reload_art(&mut self, cx: &mut Cx) {
        self.hero_task = None;
        let Some(path) = self
            .song()
            .and_then(|s| media_path(&self.root, s.background_hash.as_deref()?))
        else {
            if let Some(old) = self.hero.take() {
                cx.drop_image(old, None);
            }
            self.palette = Theme::default();
            return;
        };
        let (blur, style, direction) = (
            self.prefs.blur,
            self.prefs.blur_style.clone(),
            self.prefs.direction.clone(),
        );
        self.hero_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { artwork::load(&path, blur, &style, &direction) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(old) = this.hero.take() {
                    cx.drop_image(old, None);
                }
                if let Some((image, palette)) = result {
                    this.hero = Some(image);
                    this.palette = palette;
                } else {
                    this.palette = Theme::default();
                }
                cx.notify();
            });
        }));
    }
    pub(super) fn load_debug(&mut self, cx: &mut Cx) {
        self.debug_task = None;
        self.copied = None;
        self.copy_timer = None;
        self.debug_rows.clear();
        if !self.prefs.debug {
            return;
        }
        let Some(song) = self.song().cloned() else {
            return;
        };
        let root = self.root.clone();
        self.debug_task = Some(cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { crate::debug::rows(&song, &root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.debug_rows = rows;
                cx.notify();
            });
        }));
    }
    fn copy_debug(&mut self, label: String, text: String, cx: &mut Cx) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(label);
        self.copy_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.copied = None;
                cx.notify();
            });
        }));
    }
    fn debug_panel(&self, cx: &Cx) -> Stateful<Div> {
        let timestamp_action = |d: Stateful<Div>, disabled: bool| {
            let d = d
                .px(r(8.))
                .py(r(4.))
                .rounded(r(4.))
                .border_1()
                .border_color(white().opacity(0.2))
                .when(disabled, |d| d.opacity(0.45).cursor_default());
            animate(d, false, move |d, f| {
                d.bg(white().opacity(if disabled { 0.1 } else { 0.1 + 0.1 * f.hover }))
            })
        };
        col()
            .id("debug")
            .absolute()
            .left(r(14.))
            .right(r(14.))
            .bottom(r(14.))
            .max_h(relative(0.94))
            .shadow_lg()
            .bg(rgba(0x000000ed))
            .border_1()
            .border_color(rgba(0xffffff29))
            .rounded(r(5.))
            .px(r(9.))
            .py(r(7.))
            .font_family(MONO)
            .line_height(r(21.6))
            .text_color(white())
            .overflow_y_scroll()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.debug_rows.iter().enumerate().map(|(i, (key, value))| {
                let text = value.clone();
                let label = key.clone();
                let copied = self.copied.as_ref() == Some(key);
                row()
                    .flex_shrink_0()
                    .gap(r(5.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("{key}:")),
                    )
                    .child(
                        button(("copy-debug", i), cx, move |s, _, cx| {
                            s.copy_debug(label.clone(), text.clone(), cx)
                        })
                        .aria_label(format!("Copy {key}"))
                        .tooltip(hint(if copied {
                            "Copied".into()
                        } else {
                            format!("Copy {key}")
                        }))
                        .when(copied, |d| d.underline())
                        .min_w_0()
                        .flex_shrink(1.)
                        .when(value == "none", |d| d.opacity(0.4))
                        .when(key == "video source", |d| d.text_color(rgb(0xff66aa)))
                        .hover(|s| s.underline().text_color(rgb(0xffd7e9)))
                        .child(div().truncate().child(value.clone())),
                    )
            }))
            .children(
                self.timestamps
                    .iter()
                    .enumerate()
                    .map(|(i, t)| div().child(format!("{}. {t}", i + 1))),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(r(6.))
                    .mt(r(8.))
                    .border_t_1()
                    .border_color(rgba(0xffffff29))
                    .pt(r(8.))
                    .child(
                        button("add-time", cx, |s, _, _| {
                            s.timestamps.push(format!(
                                "{}:{:06.3}",
                                (s.position / 60.) as usize,
                                s.position % 60.
                            ))
                        })
                        .map(|d| timestamp_action(d, false))
                        .child("Add timestamp"),
                    )
                    .child(
                        button("copy-list", cx, |s, _, cx| {
                            if !s.timestamps.is_empty() {
                                s.copy_debug("timestamps".into(), s.timestamps.join("\n"), cx)
                            }
                        })
                        .map(|d| timestamp_action(d, self.timestamps.is_empty()))
                        .child(
                            if self.copied.as_deref() == Some("timestamps") {
                                "Copied"
                            } else {
                                "Copy list"
                            },
                        ),
                    )
                    .child(
                        button("clear-times", cx, |s, _, _| s.timestamps.clear())
                            .map(|d| timestamp_action(d, self.timestamps.is_empty()))
                            .child("Clear"),
                    ),
            )
    }
    pub(super) fn caption_edge(&self) -> f32 {
        if self.fullscreen { 22. } else { 16. }
    }

    fn caption(&self, cx: &Cx) -> Div {
        let pos = &self.prefs.caption_position;
        let motion = &self.motion.caption;
        let song = self.song();
        let title = song
            .map(|s| self.prefs.title(s))
            .unwrap_or("A little more rhythm.");
        let artist = song
            .map(|s| self.prefs.artist(s))
            .unwrap_or("Your osu! song list. A whole new way to listen.");
        let width = self.width();
        let size = if self.fullscreen {
            (width * 0.045).clamp(32., 76.)
        } else if width <= 400. {
            25.
        } else if self.small() {
            30.
        } else if width <= 850. {
            26.
        } else if width <= 1100. {
            31.
        } else if self.height() <= 760. {
            29.
        } else if width >= 1550. {
            48.
        } else {
            (width * 0.03).clamp(25., 44.)
        };
        let edge = self.caption_edge();
        col()
            .absolute()
            .inset_0()
            .p(r(edge))
            .when(pos.starts_with("bottom"), |d| {
                d.justify_end().when(self.fullscreen, |d| {
                    d.pb(r(
                        edge + self.transport_height() * self.motion.transport.fraction
                    ))
                })
            })
            .when(pos == "left-center" || pos == "right-center", |d| {
                d.justify_center()
            })
            .child(
                col()
                    .w_full()
                    .relative()
                    .items_start()
                    .when(pos.contains("right"), |d| d.text_right().items_end())
                    .when(pos == "top-center" || pos == "bottom-center", |d| {
                        d.text_center().items_center()
                    })
                    .top(motion.offset.y)
                    .left(motion.offset.x)
                    .opacity(motion.opacity)
                    .cursor(if matches!(self.drag, Some(Drag::Caption { .. })) {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.drag = Some(Drag::Caption {
                                start: event.position,
                                offset: None,
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        col()
                            .relative()
                            .max_w_full()
                            .child(read_bounds(motion.bounds.clone()))
                            .child(
                                div()
                                    .font_weight(FontWeight::BLACK)
                                    .text_size(r(size))
                                    .line_height(r(size * 1.13))
                                    .mb(r(10.))
                                    .child(Tracked {
                                        text: title.to_owned().into(),
                                        spacing: -0.04,
                                        max_width: Some(
                                            self.stage_bounds.get().size.width
                                                - px(edge * 2. * self.zoom),
                                        ),
                                    }),
                            )
                            .child(
                                div()
                                    .text_color(rgb(0xd7c9dc))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(self.fullscreen, |d| {
                                        d.text_size(r((width * 0.014).clamp(16., 21.)))
                                    })
                                    .line_height(r(24.))
                                    .child(artist.to_owned()),
                            )
                            .when_some(song.filter(|s| !s.source.is_empty()), |d, s| {
                                d.child(
                                    div()
                                        .mt(r(6.))
                                        .text_color(rgb(0xb5a5bf))
                                        .child(s.source.clone()),
                                )
                            }),
                    ),
            )
    }
    pub(super) fn stage(&mut self, w: &Window, cx: &Cx) -> Div {
        let t = self.theme();
        let p = &self.prefs;
        let b = self.stage_bounds.get();
        let scale = w.scale_factor();
        // Keep the existing video texture during a panel slide. Reconfigure
        // libmpv once the stage reaches its final size.
        let moving = [
            &self.motion.list,
            &self.motion.settings,
            &self.motion.transport,
        ]
        .iter()
        .any(|m| m.fraction > 0. && m.fraction < 1.);
        let width = (f32::from(b.size.width) * scale).clamp(1., 4096.) as u32;
        let height = (f32::from(b.size.height) * scale).clamp(1., 4096.) as u32;
        let (width, height) = match &self.view {
            Some((w, h, ..)) if moving => (*w, *h),
            _ => (width, height),
        };
        let fft_size = if p.visualizer.enabled {
            p.visualizer.fft_size
        } else {
            0
        };
        let view = (
            width,
            height,
            !self.fullscreen,
            p.blur,
            p.blur_style.clone(),
            p.direction.clone(),
            fft_size,
        );
        if self.view.as_ref() != Some(&view) {
            self.send(Command::View {
                width,
                height,
                cover: !self.fullscreen,
                blur: p.blur,
                style: p.blur_style.clone(),
                direction: p.direction.clone(),
                fft_size,
            });
            self.view = Some(view);
        }
        let stage = self.stage_bounds.clone();
        let owner = cx.entity_id();
        let full = self.fullscreen;
        let small = self.small();
        let mut panel = div()
            .relative()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(self.small(), |s| {
                s.h(r(((self.height()
                    - 13.
                    - if self.fullscreen {
                        0.
                    } else {
                        self.transport_height() * self.motion.transport.fraction
                    })
                    * 0.42
                    - 4.)
                    .max(160.)))
                    .w_full()
                    .rounded(r(15.))
                    .border_1()
                    .border_color(rgba(0xffffff0c))
            })
            .when(!self.small(), |s| s.flex_1().h_full())
            .bg(t.app)
            .when(self.video.is_none(), |d| {
                d.child(
                    img(artwork::backdrop())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .when(small, |d| d.rounded(r(14.))),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    w.focus(&this.focus, cx);
                    if e.click_count == 2 {
                        w.zoom_window();
                    } else if !this.fullscreen {
                        w.start_window_move();
                    }
                }),
            )
            .child(
                canvas(
                    move |bounds, window, _| {
                        if stage.replace(bounds).size != bounds.size {
                            // Layout is resolved after we send the previous size to the video worker.
                            window.on_next_frame(move |_, cx| cx.notify(owner));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .when_some(self.hero.clone(), |s, image| {
                s.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(small, |d| d.rounded(r(14.)))
                        .opacity(if full { 0.92 } else { 0.9 }),
                )
            })
            .when_some(self.video.clone(), |s, image| {
                s.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(small, |d| d.rounded(r(14.)))
                        .with_animation(
                            ("video-fade", self.generation as usize),
                            fade(220),
                            |d, f| d.opacity(f),
                        ),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(if self.fullscreen { 0.4375 } else { 1. })
                    .child(grain()),
            )
            .when(!small, |d| {
                let mut stage = d;
                for (left, opacity) in [
                    (p.list_left, self.motion.list.opacity),
                    (!p.list_left, self.motion.settings.opacity),
                ] {
                    if opacity > 0. {
                        stage = stage.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .w(r(44.))
                                .when(left, |d| d.left_0())
                                .when(!left, |d| d.right_0())
                                .bg(gradient(
                                    if left { 90. } else { 270. },
                                    black().opacity(0.075 * opacity),
                                    transparent_black(),
                                )),
                        );
                    }
                }
                stage
            })
            .when(!small && !full && self.motion.transport.opacity > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(r(34.))
                        .bg(gradient(
                            0.,
                            black().opacity(0.055 * self.motion.transport.opacity),
                            transparent_black(),
                        )),
                )
            })
            .when(p.dim > 0., |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(small, |d| d.rounded(r(14.)))
                        .bg(black().opacity(p.dim / 100.)),
                )
            });
        if p.visualizer.enabled && self.playing {
            let preview = self.color_draft.as_ref().map(|draft| {
                let mut settings = p.visualizer.clone();
                draft.apply(&mut settings);
                settings
            });
            panel = panel.child(self.visualizer.render(
                preview.as_ref().unwrap_or(&p.visualizer),
                &self.spectrum,
                &self.waveform,
                t.accent,
                t.pale,
            ));
        }
        if p.caption {
            panel = panel.child(self.caption(cx));
        }
        if p.debug && self.current.is_some() {
            panel = panel.child(self.debug_panel(cx));
        }
        panel
    }
}
