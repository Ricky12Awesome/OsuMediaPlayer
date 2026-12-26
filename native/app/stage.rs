use super::*;

// Add letter spacing while preserving the shaping engine's glyph clusters.
#[derive(IntoElement)]
struct Tracked {
    text: SharedString,
    spacing: f32,
    max_width: Option<Pixels>,
}
impl RenderOnce for Tracked {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let style = w.text_style();
        let font_size = style.font_size.to_pixels(w.rem_size());
        let line_height = w.line_height();
        let run = TextRun {
            len: self.text.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        if self.text.contains('\n') {
            return div().child(self.text).into_any_element();
        }
        let mut line = w
            .text_system()
            .shape_line(self.text.clone(), font_size, &[run], None);
        let mut runs = line.runs.clone();
        let mut advance = px(0.);
        let mut previous = None;
        for run in &mut runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                if previous.is_some_and(|i| i != glyph.index) {
                    advance += font_size * self.spacing;
                }
                previous = Some(glyph.index);
                glyph.position.x += advance;
            }
            run.glyphs = ShapedGlyphs::from_vec(glyphs);
        }
        let width = (line.width + advance).max(px(0.));
        if self.max_width.is_some_and(|max| width > max) {
            return div().child(self.text).into_any_element();
        }
        *line = Arc::new(LineLayout {
            width,
            font_size,
            runs,
            ascent: line.ascent,
            descent: line.descent,
            len: line.len,
        });
        let align = style.text_align;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _ = line.paint(
                    bounds.origin,
                    line_height,
                    align,
                    Some(bounds.size.width),
                    window,
                    cx,
                );
            },
        )
        .h(line_height)
        .w(width)
        .into_any_element()
    }
}

#[derive(Default)]
pub(super) struct DebugPanel {
    rows: Vec<(String, String)>,
    pub timestamps: Vec<String>,
    task: Option<Task<()>>,
    copied: Option<String>,
    copy_timer: Option<Task<()>>,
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
        let blur = self.prefs.background_blur();
        self.hero_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { artwork::load(&path, blur) })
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
        self.debug.task = None;
        self.debug.copied = None;
        self.debug.copy_timer = None;
        self.debug.rows.clear();
        if !self.prefs.debug {
            return;
        }
        let Some(song) = self.song().cloned() else {
            return;
        };
        let root = self.root.clone();
        self.debug.task = Some(cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { crate::debug::rows(&song, &root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.debug.rows = rows;
                cx.notify();
            });
        }));
    }
    fn copy_debug(&mut self, label: String, text: String, cx: &mut Cx) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.debug.copied = Some(label);
        self.debug.copy_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.debug.copied = None;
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
            .children(self.debug.rows.iter().enumerate().map(|(i, (key, value))| {
                let text = value.clone();
                let label = key.clone();
                let copied = self.debug.copied.as_ref() == Some(key);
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
                        .when(key == "video source", |d| d.text_color(theme(cx).bright))
                        .hover(|s| s.underline())
                        .child(div().truncate().child(value.clone())),
                    )
            }))
            .children(
                self.debug
                    .timestamps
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
                            s.debug.timestamps.push(format!(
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
                            if !s.debug.timestamps.is_empty() {
                                s.copy_debug("timestamps".into(), s.debug.timestamps.join("\n"), cx)
                            }
                        })
                        .map(|d| timestamp_action(d, self.debug.timestamps.is_empty()))
                        .child(
                            if self.debug.copied.as_deref() == Some("timestamps") {
                                "Copied"
                            } else {
                                "Copy list"
                            },
                        ),
                    )
                    .child(
                        button("clear-times", cx, |s, _, _| s.debug.timestamps.clear())
                            .map(|d| timestamp_action(d, self.debug.timestamps.is_empty()))
                            .child("Clear"),
                    ),
            )
    }

    fn caption(&self, cx: &Cx) -> Div {
        let (x, y) = self.prefs.caption_position.anchor();
        let motion = &self.motion.caption;
        let song = self.song();
        let (title, artist) = song.map_or(("Nothing playing", "Pick a song to start"), |s| {
            (self.prefs.title(s), self.prefs.artist(s))
        });
        let stage = self
            .stage_bounds
            .get()
            .size
            .map(|n| f32::from(n) / self.zoom);
        let size = (stage.width.min(stage.height * 1.8) * 0.048).clamp(22., 64.);
        let edge = caption_edge(stage.width);
        col()
            .absolute()
            .inset_0()
            .p(r(edge))
            .when(y == 0.5, |d| d.justify_center())
            .when(y == 1., |d| {
                d.justify_end()
                    .when(self.fullscreen, |d| d.pb(r(edge + self.transport_inset())))
            })
            .child(
                col()
                    .w_full()
                    .relative()
                    .items_start()
                    .when(x == 0.5, |d| d.text_center().items_center())
                    .when(x == 1., |d| d.text_right().items_end())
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
                            .text_color(white())
                            .child(
                                div()
                                    .font_weight(FontWeight::BLACK)
                                    .text_size(r(size))
                                    .line_height(r(size * 1.15))
                                    .child(Tracked {
                                        text: title.to_owned().into(),
                                        spacing: -0.03,
                                        max_width: Some(px((stage.width - edge * 2.) * self.zoom)),
                                    }),
                            )
                            .child(
                                div()
                                    .mt(r(4.))
                                    .text_size(r((size * 0.42).clamp(14., 22.)))
                                    .line_height(r((size * 0.42).clamp(14., 22.) * 1.4))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(white().opacity(0.85))
                                    .child(artist.to_owned()),
                            )
                            .when_some(song.filter(|s| !s.source.is_empty()), |d, s| {
                                d.child(
                                    div()
                                        .mt(r(2.))
                                        .small()
                                        .text_color(white().opacity(0.65))
                                        .child(s.source.clone()),
                                )
                            }),
                    ),
            )
    }

    /// Darkens the artwork behind the caption, so any image leaves it readable.
    fn scrim(&self) -> Div {
        let (x, y) = self.prefs.caption_position.anchor();
        let shade = black().opacity(0.62);
        let layer = div().absolute();
        if y == 0.5 {
            return layer
                .top_0()
                .bottom_0()
                .w(relative(0.6))
                .when(x == 0., |d| d.left_0())
                .when(x == 1., |d| d.right_0())
                .bg(gradient(
                    if x == 0. { 90. } else { 270. },
                    shade,
                    transparent_black(),
                ));
        }
        layer
            .left_0()
            .right_0()
            .h(relative(0.55))
            .max_h(r(320.))
            .when(y == 0., |d| d.top_0())
            .when(y == 1., |d| d.bottom_0())
            .bg(gradient(
                if y == 0. { 180. } else { 0. },
                shade,
                transparent_black(),
            ))
    }

    /// Snaps a dragged caption to the nearest anchor and slides it there.
    pub(super) fn drop_caption(&mut self, p: Point<Pixels>, cx: &mut Cx) {
        let stage = self.stage_bounds.get();
        let ratio = |n: Pixels, start: Pixels, length: Pixels| {
            ((n - start) / length.max(px(1.))).clamp(0., 1.)
        };
        let position = prefs::CaptionPosition::nearest(
            ratio(p.x, stage.left(), stage.size.width),
            ratio(p.y, stage.top(), stage.size.height),
        );
        let (x, y) = position.anchor();
        let caption = self.motion.caption.bounds.get().size;
        let edge = px(caption_edge(f32::from(stage.size.width) / self.zoom) * self.zoom);
        let covered = if self.fullscreen && y == 1. {
            px(self.transport_inset() * self.zoom)
        } else {
            px(0.)
        };
        let origin = point(
            stage.left() + edge + (stage.size.width - edge * 2. - caption.width) * x,
            stage.top() + edge + (stage.size.height - edge * 2. - caption.height) * y - covered,
        );
        self.motion.caption.settle(origin, cx);
        self.prefs.caption_position = position;
    }

    /// Tells the engine what to render, once the stage has settled on a size.
    fn update_view(&mut self, w: &Window) {
        let moving = [
            &self.motion.list,
            &self.motion.settings,
            &self.motion.transport,
        ]
        .iter()
        .any(|m| m.fraction > 0. && m.fraction < 1.);
        let pixels = |n: Pixels| (f32::from(n) * w.scale_factor()).clamp(1., 4096.) as u32;
        let size = self.stage_bounds.get().size.map(pixels);
        // Keep the existing video texture while a panel slides.
        let (width, height) = match &self.view {
            Some(view) if moving => (view.video.width, view.video.height),
            _ => (size.width, size.height),
        };
        let view = engine::View {
            video: engine::VideoView {
                width,
                height,
                cover: !self.fullscreen,
                blur: self.prefs.background_blur(),
            },
            fft_size: if self.prefs.visualizer.enabled {
                self.prefs.visualizer.fft_size
            } else {
                0
            },
        };
        if self.view != Some(view) {
            self.send(Command::View(view));
            self.view = Some(view);
        }
    }

    pub(super) fn stage(&mut self, w: &Window, cx: &Cx) -> Div {
        self.update_view(w);
        let t = theme(cx);
        let p = &self.prefs;
        let bounds = self.stage_bounds.clone();
        let owner = cx.entity_id();
        let layer = |image| {
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        };
        let mut stage = div()
            .relative()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(t.app)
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
                    move |b, window, _| {
                        if bounds.replace(b).size != b.size {
                            // Layout resolves after the previous size went to the video worker.
                            window.on_next_frame(move |_, cx| cx.notify(owner));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .when(self.hero.is_none() && self.video.is_none(), |d| {
                d.child(layer(artwork::backdrop()).object_fit(ObjectFit::Fill))
            })
            .when_some(self.hero.clone(), |d, image| d.child(layer(image)))
            .when_some(self.video.clone(), |d, image| {
                d.child(layer(image).with_animation(
                    ("video-fade", self.generation as usize),
                    fade(220),
                    |d, f| d.opacity(f),
                ))
            })
            .when(p.dim > 0., |d| {
                d.child(div().absolute().inset_0().bg(black().opacity(p.dim / 100.)))
            });
        if p.visualizer.enabled && self.playing {
            // Show an unconfirmed color without saving it.
            let preview = self.panel.color.as_ref().map(|draft| {
                let mut settings = p.visualizer.clone();
                draft.apply(&mut settings);
                settings
            });
            stage = stage.child(self.visualizer.render(
                preview.as_ref().unwrap_or(&p.visualizer),
                &self.spectrum,
                &self.waveform,
                t.accent,
                t.pale,
            ));
        }
        stage
            .when(p.caption, |d| d.child(self.scrim()).child(self.caption(cx)))
            .when(p.debug && self.current.is_some(), |d| {
                d.child(self.debug_panel(cx))
            })
    }
}

fn caption_edge(width: f32) -> f32 {
    if width < 600. { 16. } else { 24. }
}
