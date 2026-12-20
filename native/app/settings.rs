mod visual;
use super::*;
use menus::option;
pub(super) use visual::ColorDraft;

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Number(RangeControl),
    Color(usize),
}

#[derive(Clone, Copy)]
pub(super) struct RangeControl {
    min: f32,
    max: f32,
    step: f32,
    index: usize,
    set: fn(&mut Preferences, usize, f32),
}

pub(super) fn choices(key: &str) -> &'static [(&'static str, &'static str)] {
    match key {
        "Blur style" => &[
            ("none", "No blur"),
            ("classic", "Classic"),
            ("frosted", "Frosted glass"),
            ("focus", "Focus blur"),
            ("directional", "Directional blur"),
        ],
        "Direction" => &[("horizontal", "Horizontal"), ("vertical", "Vertical")],
        "Visualizer style" => &[
            ("circle", "Circle bars"),
            ("ring", "Ripple ring"),
            ("line", "Line bars"),
            ("wire-line", "Wire line"),
            ("ripple-line", "Ripple line"),
        ],
        "Line placement" => &[
            ("top", "Top"),
            ("bottom", "Bottom"),
            ("left", "Left"),
            ("right", "Right"),
            ("middle-horizontal", "Middle horizontal"),
            ("middle-vertical", "Middle vertical"),
        ],
        "Analysis mode" => &[
            ("spectrum", "FFT spectrum"),
            ("waveform", "Waveform"),
            ("energy", "Loudness / energy"),
        ],
        "FFT size" => &[
            ("256", "256"),
            ("512", "512"),
            ("1024", "1024"),
            ("2048", "2048"),
            ("4096", "4096"),
            ("8192", "8192"),
        ],
        "Frequency spacing" => &[("log", "Logarithmic"), ("linear", "Linear")],
        "Visualizer colors" => &[("theme", "Current theme"), ("custom", "Custom gradient")],
        "Frame rate" => &[("0", "Max frame rate"), ("30", "30 FPS"), ("60", "60 FPS")],
        "Render resolution" => &[("50", "50%"), ("75", "75%"), ("100", "100%")],
        _ => &[],
    }
}
// The 170px field has room for 15 monospace characters at 16px.
// Prefer natural breaks while still wrapping unbroken directory names.
fn wrap_folder(path: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let all = path.graphemes(true).collect::<Vec<_>>();
    let mut rest = all.as_slice();
    let mut lines = Vec::new();
    while rest.len() > 15 {
        let at = rest[..15]
            .iter()
            .rposition(|c| matches!(*c, "-" | " "))
            .map_or(15, |p| p + 1);
        lines.push(rest[..at].join(""));
        rest = &rest[at..];
    }
    lines.push(rest.join(""));
    lines.join("\n")
}

fn label(text: &'static str, symbol: &str) -> Div {
    row()
        .gap(r(7.))
        .text_color(rgb(0xc69fb9))
        .font_weight(FontWeight::EXTRA_BOLD)
        .when(!symbol.is_empty(), |s| s.child(glyph(symbol, 16.)))
        .child(Tracked {
            text: text.into(),
            spacing: 0.11,
            max_width: None,
        })
}
fn field(name: impl Into<SharedString>) -> Div {
    row()
        .min_h(r(40.))
        .mt(r(8.))
        .gap(r(12.))
        .justify_between()
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_color(rgb(0xd8c8df))
        .child({
            let name = name.into();
            row()
                .flex_1()
                .gap(r(7.))
                .when(matches!(name.as_ref(), "Panel" | "Controls"), |d| {
                    d.child(glyph(
                        if name == "Panel" {
                            "PanelLeft"
                        } else {
                            "SlidersHorizontal"
                        },
                        15.,
                    ))
                })
                .child(name)
        })
}
fn choice(
    id: impl Into<ElementId>,
    text: &'static str,
    active: bool,
    t: Theme,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    button(id, cx, action)
        .h(r(40.))
        .min_w(r(52.))
        .px(r(12.))
        .text_color(rgb(0x927e9e))
        .bg(t.app)
        .border_1()
        .border_color(t.border)
        .when(active, |s| {
            s.text_color(t.pale)
                .bg(t.accent.opacity(0.1))
                .border_color(t.accent)
        })
        .hover(move |s| s.text_color(t.pale).border_color(t.accent))
        .child(text)
}
fn action(
    label: &'static str,
    symbol: &str,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    button(label, cx, f)
        .flex_1()
        .min_w_0()
        .gap(r(8.))
        .px(r(5.))
        .min_h(r(44.))
        .text_color(rgb(0xc0a8cd))
        .font_weight(FontWeight::EXTRA_BOLD)
        .bg(rgba(0xffffff07))
        .border_1()
        .border_color(rgba(0xffffff10))
        .hover(|s| s.bg(rgba(0xffffff0d)))
        .when(!symbol.is_empty(), |s| s.child(glyph(symbol, 15.)))
        .child(label)
}
impl Music {
    fn switch(
        &self,
        name: &'static str,
        value: bool,
        set: fn(&mut Preferences, bool),
        cx: &Cx,
    ) -> Div {
        field(name).child(choice(
            name,
            if value { "On" } else { "Off" },
            value,
            self.theme(),
            cx,
            move |s, _, cx| {
                set(&mut s.prefs, !value);
                if name == "Show Videos" {
                    s.update_video(cx);
                }
                if name == "Debug mode" {
                    s.load_debug(cx);
                }
                s.sync_services();
                s.changed(cx);
            },
        ))
    }
    fn picker(&self, key: &'static str, current: &str, cx: &Cx) -> Div {
        let index = choices(key)
            .iter()
            .position(|(k, _)| *k == current)
            .unwrap_or(0);
        let t = self.theme();
        field(key).child(
            button(key, cx, move |s, w, cx| {
                s.show_popup(Popup::Picker(key), w, cx);
                s.filter_cursor = index;
            })
            .w(r(150.))
            .font_weight(FontWeight::SEMIBOLD)
            .max_w(relative(0.55))
            .px(r(10.))
            .h(r(40.))
            .border_1()
            .border_color(t.border)
            .bg(t.app)
            .child(div().flex_1().truncate().child(choices(key)[index].1))
            .child(glyph("ChevronDown", 14.)),
        )
    }
    pub(super) fn picker_menu(&self, key: &'static str, cx: &Cx) -> Div {
        col().children(choices(key).iter().enumerate().map(|(i, (_, title))| {
            option(
                ("choice", i),
                *title,
                i == self.filter_cursor,
                self.theme(),
                cx,
                move |s, _, cx| s.pick(key, i, cx),
            )
        }))
    }
    pub(super) fn pick(&mut self, key: &str, i: usize, cx: &mut Cx) {
        let value = choices(key)[i].0;
        let v = &mut self.prefs.visualizer;
        match key {
            "Blur style" => self.prefs.blur_style = value.into(),
            "Direction" => self.prefs.direction = value.into(),
            "Visualizer style" => v.style = value.into(),
            "Line placement" => v.line_position = value.into(),
            "Analysis mode" => v.mode = value.into(),
            "FFT size" => v.fft_size = value.parse().unwrap(),
            "Frequency spacing" => v.frequency_scale = value.into(),
            "Visualizer colors" => v.color_mode = value.into(),
            "Frame rate" => v.max_fps = value.parse().unwrap(),
            "Render resolution" => v.resolution = value.parse().unwrap(),
            _ => return,
        }
        if matches!(key, "Blur style" | "Direction") {
            self.reload_art(cx);
        }
        self.popup = None;
        self.changed(cx);
    }
    pub(super) fn commit_edit(&mut self, cx: &mut Cx) {
        let Some((_, edit)) = self.editing.take() else {
            return;
        };
        let value = self.editor.read(cx).content.clone();
        let value = value.trim();
        match edit {
            Edit::Number(range) => {
                if let Ok(number) = value.parse::<f32>()
                    && number.is_finite()
                {
                    let f = (number - range.min) / (range.max - range.min).max(f32::EPSILON);
                    self.adjust(range, f.clamp(0., 1.), cx);
                }
            }
            Edit::Color(i) => {
                let hex = value.strip_prefix('#').unwrap_or(value);
                if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let color = format!("#{}", hex.to_ascii_lowercase());
                    self.color_draft = Some(ColorDraft::new(i, &color));
                }
            }
        }
        self.changed(cx);
    }
    fn editable(
        &self,
        key: SharedString,
        text: String,
        unit: &str,
        edit: Edit,
        cx: &Cx,
    ) -> AnyElement {
        if self
            .editing
            .as_ref()
            .is_some_and(|(active, _)| active == &key)
        {
            return row()
                .w(r(100.))
                .px(r(6.))
                .rounded(r(5.))
                .border_1()
                .border_color(self.theme().accent)
                .bg(self.theme().app)
                .child(self.editor.clone())
                .into_any_element();
        }
        let label = format!("{text}{unit}");
        button(key.clone(), cx, move |s, w, cx| {
            s.commit_edit(cx);
            s.editing = Some((key.clone(), edit));
            s.editor.update(cx, |input, cx| {
                input.reset(w, cx);
                input.content = text.clone().into();
                input.focus(w, cx);
            });
        })
        .min_w(r(82.))
        .h(r(40.))
        .justify_end()
        .px(r(8.))
        .border_1()
        .border_color(self.theme().border)
        .bg(self.theme().app)
        .text_color(rgb(0xd5bbdf))
        .font_weight(FontWeight::NORMAL)
        .cursor(CursorStyle::IBeam)
        .hover(|d| d.bg(rgba(0xffffff0e)))
        .child(label)
        .into_any_element()
    }
    fn slider(
        &self,
        name: impl Into<SharedString>,
        unit: &str,
        value: f32,
        range: RangeControl,
        cx: &Cx,
    ) -> Div {
        let t = self.theme();
        let bounds = Rc::new(Cell::default());
        let f = ((value - range.min) / (range.max - range.min).max(0.0001)).clamp(0., 1.);
        let text = format!("{value:.2}");
        let text = text.trim_end_matches('0').trim_end_matches('.').to_string();
        let name = name.into();
        let key = format!("edit-{name}-{}", range.index);
        let slider_id = SharedString::from(format!("slider-{name}-{}", range.index));
        col()
            .flex_shrink_0()
            .child(field(name.clone()).child(self.editable(
                key.into(),
                text,
                unit,
                Edit::Number(range),
                cx,
            )))
            .child(
                row()
                    .id(slider_id)
                    .role(Role::Slider)
                    .aria_label(name)
                    .aria_numeric_value(value as f64)
                    .aria_min_numeric_value(range.min as f64)
                    .aria_max_numeric_value(range.max as f64)
                    .aria_numeric_value_step(range.step as f64)
                    .relative()
                    .h(r(24.))
                    .mt(r(5.))
                    .cursor_pointer()
                    .child(read_bounds(bounds.clone()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.drag = Some(Drag::Value(bounds.get(), range));
                            s.pointer(e.position, cx);
                        }),
                    )
                    .child(
                        div()
                            .rounded_full()
                            .h(r(5.))
                            .w_full()
                            .bg(t.range)
                            .child(div().w(relative(f)).h_full().rounded_full().bg(t.accent)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(f))
                            .ml(r(-8.))
                            .size(r(16.))
                            .rounded_full()
                            .border_2()
                            .border_color(t.app)
                            .bg(t.pale),
                    ),
            )
    }
    pub(super) fn adjust(&mut self, range: RangeControl, f: f32, cx: &mut Cx) {
        let v = range.min + ((range.max - range.min) * f / range.step).round() * range.step;
        let before = self.prefs.blur;
        (range.set)(&mut self.prefs, range.index, v.clamp(range.min, range.max));
        if self.prefs.blur != before && self.prefs.blur_style != "none" {
            self.reload_art(cx);
        }
    }
    fn transfer(&self, visualizer: bool, cx: &Cx) -> Div {
        let kind = if visualizer {
            "Visualizer settings"
        } else {
            "Favorites"
        };
        let slot = visualizer as usize;
        col()
            .child(
                div()
                    .mt(r(5.))
                    .line_height(r(27.2))
                    .text_color(rgb(0x9a85a6))
                    .child(if visualizer {
                        "Import replaces all visualizer settings."
                    } else {
                        "Import adds songs to your existing favorites."
                    }),
            )
            .child(
                row()
                    .mt(r(19.))
                    .gap(r(10.))
                    .child(action("Export", "Download", cx, move |s, _, cx| {
                        let name = if visualizer {
                            "osu-media-player-visualizer.json"
                        } else {
                            "osu-media-player-favorites.json"
                        };
                        let dir = dirs::download_dir()
                            .or_else(dirs::home_dir)
                            .unwrap_or_default();
                        let path = cx.prompt_for_new_path(&dir, Some(name));
                        let doc = s.prefs.export(visualizer);
                        cx.spawn(async move |this, cx| {
                            if let Ok(Ok(Some(path))) = path.await {
                                let result = cx
                                    .background_executor()
                                    .spawn(async move {
                                        std::fs::write(
                                            path,
                                            serde_json::to_vec_pretty(&doc).unwrap(),
                                        )
                                    })
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    s.transfer_notice[slot] = Some(match result {
                                        Ok(()) => format!("{kind} exported."),
                                        Err(e) => e.to_string(),
                                    });
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }))
                    .child(action("Import", "Upload", cx, move |_, _, cx| {
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some("Import".into()),
                        });
                        cx.spawn(async move |this, cx| {
                            if let Ok(Ok(Some(paths))) = paths.await
                                && let Some(path) = paths.into_iter().next()
                            {
                                let data = cx
                                    .background_executor()
                                    .spawn(async move {
                                        anyhow::ensure!(
                                            path.metadata()?.len() <= 5 * 1024 * 1024,
                                            "The file is too large to import."
                                        );
                                        Ok::<_, anyhow::Error>(std::fs::read(path)?)
                                    })
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    s.transfer_notice[slot] = Some(
                                        match data
                                            .and_then(|bytes| s.prefs.import(visualizer, &bytes))
                                        {
                                            Ok(()) => {
                                                if !visualizer && s.query.favorites.is_some() {
                                                    s.requery(false, cx);
                                                }
                                                format!("{kind} imported.")
                                            }
                                            Err(e) => e.to_string(),
                                        },
                                    );
                                    s.changed(cx);
                                });
                            }
                        })
                        .detach();
                    })),
            )
            .when_some(self.transfer_notice[slot].clone(), |d, notice| {
                d.child(div().mt(r(7.)).text_color(rgb(0x9a85a6)).child(notice))
            })
    }
    fn general(&self, cx: &Cx) -> Div {
        let p = &self.prefs;
        let t = self.theme();
        let mut panel = col()
            .gap(r(17.))
            .mt(r(12.))
            .flex_shrink_0()
            .child(
                col()
                    .child(label("OSU!LAZER SONG LIST", "FolderOpen"))
                    .child(
                        field("Folder").child(
                            div()
                                .w(r(170.))
                                .px(r(8.))
                                .py(r(6.))
                                .border_1()
                                .border_color(t.border)
                                .rounded(r(6.))
                                .bg(t.app)
                                .font_family(MONO)
                                .line_height(r(21.6))
                                .font_weight(FontWeight::NORMAL)
                                .text_right()
                                .text_color(rgb(0xd5bbdf))
                                .child(wrap_folder(&self.root.to_string_lossy())),
                        ),
                    )
                    .child(
                        row()
                            .mt(r(19.))
                            .gap(r(10.))
                            .child(
                                action("Choose folder", "FolderOpen", cx, |s, _, cx| {
                                    s.choose_folder(cx)
                                })
                                .bg(t.accent)
                                .text_color(rgb(0x2c1424)),
                            )
                            .child(action("Refresh song list", "RefreshCw", cx, |s, _, cx| {
                                if !s.loading {
                                    s.reload(cx)
                                }
                            })),
                    ),
            )
            .child(
                col()
                    .child(label("FAVORITES", "FolderHeart"))
                    .child(self.transfer(false, cx)),
            );
        for (name, first, second, active) in [
            ("Panel", "Left", "Right", p.list_left),
            ("Controls", "Left", "Center", p.controls_left),
        ] {
            panel = panel.child(
                field(name).mt_0().child(
                    row()
                        .gap(r(8.))
                        .children([(first, true), (second, false)].into_iter().map(
                            |(text, left)| {
                                choice(
                                    (name, left as usize),
                                    text,
                                    active == left,
                                    t,
                                    cx,
                                    move |s, _, cx| {
                                        if name == "Panel" {
                                            s.prefs.list_left = left;
                                        } else {
                                            s.prefs.controls_left = left;
                                        }
                                        s.changed(cx);
                                    },
                                )
                            },
                        )),
                ),
            );
        }
        let cache = self.cache_bytes;
        panel
            .child(
                col()
                    .child(label("APPEARANCE", "Palette"))
                    .child(self.switch("Show Videos", p.videos, |p, v| p.videos = v, cx))
                    .child(self.switch("Dynamic Theme", p.dynamic, |p, v| p.dynamic = v, cx))
                    .child(self.switch("Show title / artist", p.caption, |p, v| p.caption = v, cx))
                    .child(self.switch(
                        "Show title unicode",
                        p.title_unicode,
                        |p, v| p.title_unicode = v,
                        cx,
                    ))
                    .child(self.switch(
                        "Show artist unicode",
                        p.artist_unicode,
                        |p, v| p.artist_unicode = v,
                        cx,
                    ))
                    .child(self.slider(
                        "Dim background",
                        "%",
                        p.dim,
                        RangeControl {
                            min: 0.,
                            max: 100.,
                            step: 1.,
                            index: 0,
                            set: |p, _, v| p.dim = v,
                        },
                        cx,
                    ))
                    .child(self.slider(
                        "Blur background",
                        "px",
                        p.blur,
                        RangeControl {
                            min: 1.,
                            max: 24.,
                            step: 1.,
                            index: 0,
                            set: |p, _, v| p.blur = v,
                        },
                        cx,
                    ))
                    .child(self.picker("Blur style", &p.blur_style, cx))
                    .when(p.blur_style == "directional", |d| {
                        d.child(self.picker("Direction", &p.direction, cx))
                    }),
            )
            .child(
                col()
                    .child(label("DISCORD", ""))
                    .child(self.switch("Rich Presence", p.discord, |p, v| p.discord = v, cx))
                    .child(
                        field("Unicode text").child(
                            row().gap(r(8.)).children(
                                [("app", "App"), ("on", "On"), ("off", "Off")]
                                    .into_iter()
                                    .map(|(key, text)| {
                                        choice(
                                            key,
                                            text,
                                            p.discord_unicode == key,
                                            t,
                                            cx,
                                            move |s, _, cx| {
                                                s.prefs.discord_unicode = key.into();
                                                s.sync_services();
                                                s.changed(cx);
                                            },
                                        )
                                    }),
                            ),
                        ),
                    ),
            )
            .child(div().text_color(rgb(0x9a85a6)).child(format!(
                "{} songs    {} beatmaps    {} collections",
                count(self.songs.len()),
                count(self.beatmaps),
                count(self.collections.len())
            )))
            .child(
                col().child(label("CACHE & SETTINGS", "Trash2")).child(
                    row()
                        .gap(r(8.))
                        .mt(r(9.))
                        .child(action("Reset", "RefreshCw", cx, |s, w, cx| {
                            s.show_popup(Popup::Reset, w, cx)
                        }))
                        .child(
                            action("Index cache", "Trash2", cx, |s, w, cx| {
                                s.show_popup(Popup::Cache, w, cx)
                            })
                            .child(format!("{:.1} MB", cache as f64 / 1048576.)),
                        ),
                ),
            )
            .child(self.switch("Debug mode", p.debug, |p, v| p.debug = v, cx))
    }

    pub(super) fn settings(&self, cx: &Cx) -> Div {
        let t = self.theme();
        let vis = self.settings_visualizer;
        col()
            .bg(t.list)
            .flex_shrink_0()
            .border_color(t.border)
            .border_r_1()
            .w(r(self.panel_width(false, self.prefs.settings_width)))
            .when(self.small(), |d| {
                d.absolute()
                    .top(r(13.))
                    .bottom_0()
                    .max_w(relative(0.93))
                    .w(r(330.))
                    .rounded(r(12.))
                    .occlude()
                    .when(self.prefs.list_left, |d| d.right(r(13.)))
                    .when(!self.prefs.list_left, |d| d.left(r(13.)))
            })
            .p(r(14.))
            .pb(r(18.))
            .text_color(rgb(0xeaddf0))
            .child(
                row()
                    .items_start()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        col().child(label("PLAYER SETTINGS", "Settings2")).child(
                            div()
                                .mt(r(2.))
                                .text_size(r(20.))
                                .line_height(r(27.))
                                .font_weight(FontWeight::BLACK)
                                .child("Settings"),
                        ),
                    )
                    .child(
                        icon("settings-close", "X", 19., cx, |s, _, cx| {
                            s.prefs.settings_open = false;
                            s.changed(cx);
                        })
                        .size(r(28.)),
                    ),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .gap(r(25.))
                    .mt(r(8.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(tab("General", "", !vis, t, cx, |s, _, _| {
                        s.settings_visualizer = false
                    }))
                    .child(tab("Visualizer", "", vis, t, cx, |s, _, _| {
                        s.settings_visualizer = true
                    })),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(if vis {
                                "visualizer-settings"
                            } else {
                                "general-settings"
                            })
                            .size_full()
                            .min_h_0()
                            .flex_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.settings_scroll[vis as usize])
                            .pr(r(15.))
                            .child(if vis {
                                self.visual_settings(cx)
                            } else {
                                self.general(cx)
                            }),
                    )
                    .child(self.scrollbar(ScrollTarget::Settings(vis as usize), cx)),
            )
    }
}
