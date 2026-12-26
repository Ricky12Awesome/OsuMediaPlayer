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

/// The settings panel's own state. None of it is saved.
pub(super) struct Panel {
    /// Shows the visualizer tab instead of the general one.
    pub visualizer: bool,
    pub scroll: [ScrollHandle; 2],
    expanded: HashSet<&'static str>,
    pub editor: Entity<TextInput>,
    pub editing: Option<(SharedString, Edit)>,
    pub color: Option<ColorDraft>,
    pub picker: Option<Picker>,
    notices: [Option<String>; 2],
}

type Pick = Rc<dyn Fn(&mut Preferences, usize)>;

/// The open choice menu.
#[derive(Clone)]
pub(super) struct Picker {
    pub labels: Vec<&'static str>,
    pub selected: usize,
    pick: Pick,
}

impl Panel {
    pub fn new(window: &mut Window, cx: &mut Cx) -> Self {
        let editor = cx.new(|cx| TextInput::new("", cx));
        cx.on_blur(&editor.focus_handle(cx), window, |s, _, cx| {
            s.commit_edit(cx)
        })
        .detach();
        Self {
            visualizer: false,
            scroll: Default::default(),
            expanded: HashSet::from(["Shape", "Audio"]),
            editor,
            editing: None,
            color: None,
            picker: None,
            notices: Default::default(),
        }
    }
    pub fn is_editing(&self, w: &Window, cx: &App) -> bool {
        self.editing.is_some() && self.editor.focus_handle(cx).is_focused(w)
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

fn label(text: &'static str, symbol: &str, cx: &Cx) -> Div {
    row()
        .gap(r(7.))
        .text_color(theme(cx).dim)
        .font_weight(FontWeight::EXTRA_BOLD)
        .when(!symbol.is_empty(), |s| s.child(glyph(symbol, 16.)))
        .child(text)
}
fn field(name: impl Into<SharedString>, cx: &Cx) -> Div {
    row()
        .min_h(r(40.))
        .mt(r(8.))
        .gap(r(12.))
        .justify_between()
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_color(theme(cx).text)
        .child({
            let name = name.into();
            row().flex_1().gap(r(7.)).child(name)
        })
}
fn choice(
    id: impl Into<ElementId>,
    text: &'static str,
    active: bool,
    t: Theme,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = button(id, cx, action)
        .h(r(40.))
        .min_w(r(52.))
        .px(r(12.))
        .rounded(r(7.))
        .border_1()
        .child(text);
    animate(d, active, move |d, f| {
        let fg = mix(t.dim, t.pale, f.hover);
        let bg = mix(t.field, t.accent.opacity(0.06), f.hover);
        d.text_color(mix(fg, t.text, f.selected))
            .bg(mix(bg, t.accent.opacity(0.1), f.selected))
            .border_color(mix(t.border, t.accent, f.selected.max(f.hover)))
    })
}

// Every settings control that opens a popup reacts and marks itself open alike.
fn popup_trigger(d: Stateful<Div>, open: bool, t: Theme) -> Control {
    let d = d.h(r(40.)).border_1().rounded(r(7.)).gap(r(7.));
    animate(d, open, move |d, f| {
        let hot = f.hover.max(f.selected);
        d.text_color(t.text)
            .border_color(mix(t.border, t.accent, hot))
            .bg(mix(t.field, t.accent.opacity(0.06), hot))
            .child(chevron(14., f.selected))
    })
}

impl Music {
    fn switch(
        &self,
        name: &'static str,
        value: bool,
        set: fn(&mut Preferences, bool),
        cx: &Cx,
    ) -> Div {
        field(name, cx).child(switch(name, value, cx, move |s, _, cx| {
            s.set(cx, |p| set(p, !value))
        }))
    }
    fn picker<T: Copy + PartialEq + 'static>(
        &self,
        name: &'static str,
        options: &'static [(T, &'static str)],
        current: T,
        set: fn(&mut Preferences, T),
        cx: &Cx,
    ) -> Div {
        let popup = Popup::Picker(name);
        let picker = Picker {
            labels: options.iter().map(|(_, label)| *label).collect(),
            selected: options
                .iter()
                .position(|(value, _)| *value == current)
                .unwrap_or(0),
            pick: Rc::new(move |p, i| set(p, options[i].0)),
        };
        let trigger = self.popup_button(name, popup, cx);
        field(name, cx).child(
            trigger
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, _| s.panel.picker = Some(picker.clone())),
                )
                .w(r(150.))
                .font_weight(FontWeight::SEMIBOLD)
                .max_w(relative(0.55))
                .pl(r(12.))
                .pr(r(10.))
                .child(div().flex_1().truncate().child(label_of(options, current)))
                .map(|d| popup_trigger(d, self.popup == Some(popup), theme(cx))),
        )
    }
    pub(super) fn picker_menu(&self, cx: &Cx) -> Div {
        let picker = self.panel.picker.as_ref();
        col().children(picker.into_iter().flat_map(|picker| {
            picker.labels.iter().enumerate().map(|(i, title)| {
                option(
                    ("choice", i),
                    *title,
                    i == picker.selected,
                    theme(cx),
                    cx,
                    move |s, _, cx| s.pick(i, cx),
                )
                .map(|d| self.option_cursor(d, i, cx))
            })
        }))
    }
    pub(super) fn pick(&mut self, i: usize, cx: &mut Cx) {
        self.popup = None;
        if let Some(picker) = self.panel.picker.take() {
            self.set(cx, |p| (picker.pick)(p, i));
        }
    }
    pub(super) fn commit_edit(&mut self, cx: &mut Cx) {
        let Some((_, edit)) = self.panel.editing.take() else {
            return;
        };
        let value = self.panel.editor.read(cx).content.clone();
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
                    self.panel.color = Some(ColorDraft::new(i, &color));
                }
            }
        }
        self.changed(cx);
    }
    fn editable(&self, key: SharedString, text: String, edit: Edit, cx: &Cx) -> AnyElement {
        let width = if matches!(edit, Edit::Number(_)) {
            82.
        } else {
            100.
        };
        if self
            .panel
            .editing
            .as_ref()
            .is_some_and(|(active, _)| active == &key)
        {
            return row()
                .w(r(width))
                .h(r(40.))
                .px(r(8.))
                .rounded(r(6.))
                .border_1()
                .border_color(self.theme().accent)
                .bg(self.theme().field)
                .font_weight(FontWeight::NORMAL)
                .text_right()
                .child(self.panel.editor.clone())
                .into_any_element();
        }
        let label = text.clone();
        button(key.clone(), cx, move |s, w, cx| {
            s.commit_edit(cx);
            s.panel.editing = Some((key.clone(), edit));
            s.panel.editor.update(cx, |input, cx| {
                input.reset(w, cx);
                input.content = text.clone().into();
                input.focus(w, cx);
            });
        })
        .w(r(width))
        .h(r(40.))
        .justify_end()
        .px(r(8.))
        .border_1()
        .border_color(self.theme().border)
        .bg(self.theme().field)
        .text_color(theme(cx).text)
        .font_weight(FontWeight::NORMAL)
        .cursor(CursorStyle::IBeam)
        .child(label)
        .into_any_element()
    }
    fn slider(
        &self,
        name: impl Into<SharedString>,
        value: f32,
        range: RangeControl,
        cx: &Cx,
    ) -> Div {
        let f = ((value - range.min) / (range.max - range.min).max(0.0001)).clamp(0., 1.);
        let text = format!("{value:.2}");
        let text = text.trim_end_matches('0').trim_end_matches('.').to_string();
        let name = name.into();
        let key = format!("edit-{name}-{}", range.index);
        let slider_id = SharedString::from(format!("slider-{name}-{}", range.index));
        col()
            .flex_shrink_0()
            .child(field(name.clone(), cx).mt(r(10.)).child(self.editable(
                key.into(),
                text,
                Edit::Number(range),
                cx,
            )))
            .child(
                slider(slider_id, name, f, track(f, cx), cx, move |b| {
                    Drag::Value(b, range)
                })
                .aria_numeric_value(value as f64)
                .aria_min_numeric_value(range.min as f64)
                .aria_max_numeric_value(range.max as f64)
                .aria_numeric_value_step(range.step as f64),
            )
    }
    pub(super) fn adjust(&mut self, range: RangeControl, f: f32, cx: &mut Cx) {
        let v = range.min + ((range.max - range.min) * f / range.step).round() * range.step;
        self.set(cx, |p| {
            (range.set)(p, range.index, v.clamp(range.min, range.max))
        });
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
                    .text_color(theme(cx).dim)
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
                                    s.panel.notices[slot] = Some(match result {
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
                                    s.panel.notices[slot] = Some(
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
            .when_some(self.panel.notices[slot].clone(), |d, notice| {
                d.child(div().mt(r(7.)).text_color(theme(cx).dim).child(notice))
            })
    }
    fn general(&self, cx: &Cx) -> Div {
        let p = &self.prefs;
        let t = self.theme();
        let folder = wrap_folder(&self.root.to_string_lossy());
        let mut panel = col()
            .gap(r(17.))
            .pt(r(12.))
            .flex_shrink_0()
            .child(
                col()
                    .child(label("OSU!LAZER SONG LIST", "FolderOpen", cx))
                    .child(
                        field("Folder", cx).child(
                            div()
                                .w(r(170.))
                                .h(r(14. + 21.6 * folder.lines().count() as f32))
                                .px(r(8.))
                                .py(r(6.))
                                .border_1()
                                .border_color(t.border)
                                .rounded(r(6.))
                                .bg(t.field)
                                .font_family(MONO)
                                .line_height(r(21.6))
                                .font_weight(FontWeight::NORMAL)
                                .text_right()
                                .text_color(t.dim)
                                .child(folder),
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
                                .map(|d| primary(d, cx)),
                            )
                            .child(
                                action("Refresh song list", "RefreshCw", cx, |s, _, cx| {
                                    if !s.loading {
                                        s.reload(cx)
                                    }
                                })
                                .disabled(self.loading),
                            ),
                    ),
            )
            .child(
                col()
                    .child(label("FAVORITES", "FolderHeart", cx))
                    .child(self.transfer(false, cx)),
            );
        for (name, first, second, active) in [
            ("Panel", "Left", "Right", p.list_left),
            ("Controls", "Left", "Center", p.controls_left),
        ] {
            panel = panel.child(
                field(name, cx).mt_0().child(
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
                    .child(label("APPEARANCE", "Palette", cx))
                    .child(self.switch("Show videos", p.videos, |p, v| p.videos = v, cx))
                    .child(self.switch("Dynamic theme", p.dynamic, |p, v| p.dynamic = v, cx))
                    .child(self.switch("Show title / artist", p.caption, |p, v| p.caption = v, cx))
                    .child(self.switch(
                        "Show title Unicode",
                        p.title_unicode,
                        |p, v| p.title_unicode = v,
                        cx,
                    ))
                    .child(self.switch(
                        "Show artist Unicode",
                        p.artist_unicode,
                        |p, v| p.artist_unicode = v,
                        cx,
                    ))
                    .child(self.slider(
                        "Dim background (%)",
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
                        "Blur background (px)",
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
                    .child(self.picker(
                        "Blur style",
                        artwork::BlurStyle::ALL,
                        p.blur_style,
                        |p, v| p.blur_style = v,
                        cx,
                    ))
                    .when(p.blur_style == artwork::BlurStyle::Directional, |d| {
                        d.child(self.picker(
                            "Direction",
                            artwork::Direction::ALL,
                            p.direction,
                            |p, v| p.direction = v,
                            cx,
                        ))
                    }),
            )
            .child(
                col()
                    .child(label("DISCORD", "", cx))
                    .child(self.switch("Rich Presence", p.discord, |p, v| p.discord = v, cx))
                    .child(field("Unicode text", cx).child(segmented(
                        "Unicode text",
                        prefs::DiscordUnicode::ALL,
                        p.discord_unicode,
                        cx,
                        |s, v, _, cx| s.set(cx, |p| p.discord_unicode = v),
                    ))),
            )
            .child(
                row()
                    .justify_around()
                    .gap(r(8.))
                    .border_y_1()
                    .border_color(t.border)
                    .my(r(7.))
                    .py(r(20.))
                    .children(
                        [
                            ("songs", self.songs.len()),
                            ("beatmaps", self.beatmaps),
                            ("collections", self.collections.len()),
                        ]
                        .map(|(label, total)| {
                            col()
                                .items_center()
                                .gap(r(4.))
                                .text_color(t.dim)
                                .child(
                                    div()
                                        .font_weight(FontWeight::BLACK)
                                        .text_size(r(18.))
                                        .line_height(r(25.))
                                        .text_color(t.text)
                                        .child(count(total)),
                                )
                                .child(label)
                        }),
                    ),
            )
            .child(
                col().child(label("CACHE & SETTINGS", "Trash2", cx)).child(
                    row()
                        .items_stretch()
                        .gap(r(6.))
                        .mt(r(9.))
                        .child(action("Reset", "RefreshCw", cx, |s, w, cx| {
                            s.show_popup(Popup::Reset, w, cx)
                        }))
                        .child(
                            button("index-cache", cx, |s, w, cx| {
                                if !s.loading {
                                    s.show_popup(Popup::Cache, w, cx);
                                }
                            })
                            .aria_label("Clear index cache")
                            .flex_1()
                            .flex_col()
                            .gap(r(2.))
                            .py(r(7.))
                            .border_1()
                            .rounded(r(7.))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .child(div().text_color(t.text).child("Index cache"))
                            .child(
                                div()
                                    .text_color(t.dim)
                                    .child(crate::debug::file_size(cache)),
                            )
                            .map(|d| {
                                animate(d, false, |d, f| {
                                    d.bg(mix(rgb(0x3a1c2b).into(), rgb(0x472031).into(), f.hover))
                                        .border_color(mix(
                                            rgb(0xbd3f60).into(),
                                            rgb(0xd45172).into(),
                                            f.hover,
                                        ))
                                })
                            })
                            .disabled(self.loading),
                        ),
                ),
            )
            .child(self.switch("Debug mode", p.debug, |p, v| p.debug = v, cx))
    }

    pub(super) fn settings(&self, cx: &Cx) -> Div {
        let t = self.theme();
        let vis = self.panel.visualizer;
        col()
            .bg(t.panel)
            .px(r(self.gutter()))
            .pt(r(12.))
            .when(self.fullscreen, |d| d.pb(r(self.transport_inset())))
            .child(
                row()
                    .justify_between()
                    .flex_shrink_0()
                    .child(div().heading().child("Settings"))
                    .child(
                        icon(
                            "settings-close",
                            "X",
                            17.,
                            "Close settings",
                            cx,
                            |s, _, cx| {
                                s.prefs.settings_open = false;
                                s.changed(cx);
                            },
                        )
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
                    .child(segmented(
                        "Settings",
                        &[(false, "General"), (true, "Visualizer")],
                        vis,
                        cx,
                        |s, v, _, _| s.panel.visualizer = v,
                    )),
            )
            .child(
                div()
                    .relative()
                    .ml(r(-5.))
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
                            .track_scroll(&self.panel.scroll[vis as usize])
                            .pl(r(5.))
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
