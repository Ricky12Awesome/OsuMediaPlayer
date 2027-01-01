//! The settings panel: titled cards whose rows each read and write one preference.
use super::*;
use menus::{check, option};
pub(super) use visual::ColorDraft;

/// Describes a numeric preference by its name, limits, unit, step and field.
macro_rules! range {
    ($name:literal, $min:literal to $max:literal $unit:literal by $step:literal, $($field:ident).+) => {
        RangeControl {
            name: $name,
            unit: $unit,
            min: $min,
            max: $max,
            step: $step,
            index: 0,
            get: |p, _| p.$($field).+ as f32,
            set: |p, _, v| p.$($field).+ = v as _,
        }
    };
}
mod visual;

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Number(RangeControl),
    Color(usize),
}

#[derive(Clone, Copy)]
pub(super) struct RangeControl {
    name: &'static str,
    unit: &'static str,
    min: f32,
    max: f32,
    step: f32,
    /// Tells apart settings that share a name.
    index: usize,
    get: fn(&Preferences, usize) -> f32,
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
    /// How the last transfer of the favorites and of the visualizer went.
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
            expanded: HashSet::from(["Shape"]),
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

/// The space between a card's edge and its rows.
const INSET: f32 = 14.;

fn card(cx: &Cx) -> Div {
    col()
        .flex_shrink_0()
        .py(r(4.))
        .rounded(r(12.))
        .bg(glass::tinted(theme(cx).raised, cx))
}
fn section(title: &'static str, card: Div) -> Div {
    col()
        .flex_shrink_0()
        .gap(r(8.))
        .child(div().pl(r(4.)).title().child(title))
        .child(card)
}

fn name(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}
/// A label and its control, which moves to its own line when both don't fit on one.
fn setting(label: Div, control: impl IntoElement) -> Div {
    row()
        .flex_shrink_0()
        .flex_wrap()
        .justify_between()
        .min_h(r(44.))
        .px(r(INSET))
        .py(r(6.))
        .gap_x(r(12.))
        .gap_y(r(6.))
        .child(label)
        .child(control)
}
/// The label of a setting whose name is not enough. The note wraps beside the control.
fn explained(text: impl Into<SharedString>, note: impl Into<SharedString>, cx: &Cx) -> Div {
    col()
        .flex_grow_1()
        .flex_basis(r(150.))
        .child(name(text))
        .child(div().small().text_color(theme(cx).dim).child(note.into()))
}
fn small_action(
    label: &'static str,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    action(label, "", cx, f).h(r(30.)).px(r(12.)).small()
}

fn plural(n: usize, name: &str) -> String {
    format!("{} {name}{}", count(n), if n == 1 { "" } else { "s" })
}
fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Music {
    fn toggle_setting(
        &self,
        label: &'static str,
        value: bool,
        set: fn(&mut Preferences, bool),
        cx: &Cx,
    ) -> Div {
        let switch = switch(label, value, cx, move |s, _, cx| {
            s.set(cx, |p| set(p, !value))
        });
        setting(name(label), switch)
    }

    /// Offers a few options side by side and more of them in a menu.
    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        options: &'static [(T, &'static str)],
        current: T,
        set: fn(&mut Preferences, T),
        cx: &Cx,
    ) -> Div {
        if options.len() <= 3 {
            let pick = move |s: &mut Self, value, _: &mut Window, cx: &mut Cx| {
                s.set(cx, |p| set(p, value))
            };
            return setting(name(label), segmented(label, options, current, cx, pick));
        }
        let popup = Popup::Picker(label);
        let open = self.popup == Some(popup);
        let picker = Picker {
            labels: options.iter().map(|(_, label)| *label).collect(),
            selected: options
                .iter()
                .position(|(value, _)| *value == current)
                .unwrap_or(0),
            pick: Rc::new(move |p, i| set(p, options[i].0)),
        };
        let shown = label_of(options, current);
        let trigger = self
            .popup_button(label, popup, cx)
            .aria_label(format!("{label}: {shown}"))
            .aria_expanded(open)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, _| s.panel.picker = Some(picker.clone())),
            )
            .w(r(150.))
            .child(div().flex_1().min_w_0().truncate().child(shown))
            .child(chevron(12., f32::from(open)));
        setting(name(label), pill(trigger, open, cx))
    }
    pub(super) fn picker_menu(&self, cx: &Cx) -> Div {
        let picker = self.panel.picker.as_ref();
        col().children(picker.into_iter().flat_map(|picker| {
            picker.labels.iter().enumerate().map(|(i, title)| {
                let selected = i == picker.selected;
                let d = option(("choice", i), *title, selected, cx, move |s, _, cx| {
                    s.pick(i, cx)
                });
                self.option_cursor(check(d, selected, cx), i, cx)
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
                let value = value.trim_end_matches(range.unit.trim_start()).trim_end();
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
        cx.notify();
    }
    /// A value that turns into a text field when clicked.
    fn editable(
        &self,
        id: SharedString,
        label: &str,
        text: String,
        unit: &str,
        edit: Edit,
        cx: &Cx,
    ) -> AnyElement {
        let t = theme(cx);
        let editing = self.panel.editing.as_ref();
        if editing.is_some_and(|(active, _)| *active == id) {
            return row()
                .flex_shrink_0()
                .w(r(84.))
                .h(r(26.))
                .px(r(7.))
                .rounded(r(7.))
                .border_1()
                .border_color(t.accent)
                .bg(t.field)
                .text_right()
                .child(self.panel.editor.clone())
                .into_any_element();
        }
        let shown = format!("{text}{unit}");
        let d = button(id.clone(), cx, move |s, w, cx| {
            s.commit_edit(cx);
            s.panel.editing = Some((id.clone(), edit));
            s.panel.editor.update(cx, |input, cx| {
                input.reset(w, cx);
                input.content = text.clone().into();
                input.focus(w, cx);
            });
        })
        .aria_label(format!("Edit {label}: {shown}"))
        .h(r(26.))
        .px(r(8.))
        .rounded(r(7.))
        .cursor(CursorStyle::IBeam)
        .child(shown);
        animate(d, false, move |d, f| {
            d.text_color(mix(t.dim, t.text, f.hover))
                .bg(t.field.opacity(f.hover * t.field.a))
        })
        .into_any_element()
    }
    fn slider(&self, range: RangeControl, cx: &Cx) -> Div {
        let RangeControl {
            name: label,
            unit,
            min,
            max,
            step,
            index,
            ..
        } = range;
        let value = (range.get)(&self.prefs, index);
        let f = ((value - min) / (max - min).max(f32::EPSILON)).clamp(0., 1.);
        let edit = self.editable(
            format!("edit-{label}-{index}").into(),
            label,
            number(value),
            unit,
            Edit::Number(range),
            cx,
        );
        col()
            .flex_shrink_0()
            .px(r(INSET))
            .py(r(5.))
            .child(
                row()
                    .justify_between()
                    .gap(r(12.))
                    .child(name(label).min_w_0().truncate())
                    // Lines the resting value up with the switches and buttons around it.
                    .child(div().flex_shrink_0().mr(r(-8.)).child(edit)),
            )
            .child(
                slider(
                    SharedString::from(format!("slider-{label}-{index}")),
                    label,
                    f,
                    track(f, cx),
                    cx,
                    move |b| Drag::Value(b, range),
                )
                .aria_numeric_value(value as f64)
                .aria_min_numeric_value(min as f64)
                .aria_max_numeric_value(max as f64)
                .aria_numeric_value_step(step as f64),
            )
    }
    pub(super) fn adjust(&mut self, range: RangeControl, f: f32, cx: &mut Cx) {
        let v = range.min + ((range.max - range.min) * f / range.step).round() * range.step;
        self.set(cx, |p| {
            (range.set)(p, range.index, v.clamp(range.min, range.max))
        });
    }

    /// Saves the favorites or the visualizer settings to a file, and reads them back.
    fn transfer(&self, visualizer: bool, label: impl Into<SharedString>, cx: &Cx) -> Div {
        let note = self.panel.notices[visualizer as usize].clone();
        let note = note.unwrap_or_else(|| {
            if visualizer {
                "Importing replaces every visualizer setting."
            } else {
                "Importing adds songs and keeps the ones you have."
            }
            .into()
        });
        setting(
            explained(label, note, cx),
            row()
                .gap(r(6.))
                .child(small_action("Export", cx, move |s, _, cx| {
                    s.export(visualizer, cx)
                }))
                .child(small_action("Import", cx, move |s, _, cx| {
                    s.import(visualizer, cx)
                })),
        )
    }
    fn export(&mut self, visualizer: bool, cx: &mut Cx) {
        let kind = if visualizer {
            "visualizer"
        } else {
            "favorites"
        };
        let name = format!("osu-media-player-{kind}.json");
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&dir, Some(&name));
        let doc = self.prefs.export(visualizer);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let write = async move { std::fs::write(path, format!("{doc:#}")) };
            let result = cx.background_executor().spawn(write).await;
            let _ = this.update(cx, |s, cx| {
                s.panel.notices[visualizer as usize] = Some(match result {
                    Ok(()) => "Exported.".into(),
                    Err(e) => e.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
    }
    fn import(&mut self, visualizer: bool, cx: &mut Cx) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = async move {
                anyhow::ensure!(
                    path.metadata()?.len() <= 5 * 1024 * 1024,
                    "The file is too large to import."
                );
                Ok(std::fs::read(path)?)
            };
            let data = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |s, cx| s.finish_transfer(visualizer, data, cx));
        })
        .detach();
    }
    fn finish_transfer(&mut self, visualizer: bool, data: anyhow::Result<Vec<u8>>, cx: &mut Cx) {
        let mut result = Ok(());
        self.set(cx, |p| {
            result = data.and_then(|bytes| p.import(visualizer, &bytes))
        });
        if result.is_ok() && !visualizer && self.query.favorites.is_some() {
            self.requery(false, cx);
        }
        self.panel.notices[visualizer as usize] = Some(match result {
            Ok(()) => "Imported.".into(),
            Err(e) => e.to_string(),
        });
    }

    fn library_settings(&self, cx: &Cx) -> Div {
        let path = self.root.to_string_lossy().into_owned();
        let totals = [
            plural(self.songs.len(), "song"),
            plural(self.beatmaps, "beatmap"),
            plural(self.collections.len(), "collection"),
        ];
        card(cx)
            .child(
                col()
                    .px(r(INSET))
                    .py(r(6.))
                    .child(
                        located(name(path.clone()).id("library-path"))
                            .relative()
                            .tooltip(hint(path))
                            .truncate()
                            // The end of a path says more than its start.
                            .text_ellipsis_start(),
                    )
                    .child(
                        div()
                            .small()
                            .text_color(theme(cx).dim)
                            .child(totals.join(" · ")),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(r(6.))
                    .px(r(INSET))
                    .py(r(6.))
                    .child(small_action("Choose folder", cx, |s, _, cx| {
                        s.choose_folder(cx)
                    }))
                    .child(
                        small_action("Refresh", cx, |s, _, cx| {
                            if !s.loading {
                                s.reload(cx)
                            }
                        })
                        .disabled(self.loading),
                    ),
            )
    }

    fn general(&self, cx: &Cx) -> Div {
        let p = &self.prefs;
        // Both settings keep their value in windows too small to show it.
        let placement = |label: &'static str, applies: bool| {
            if applies {
                name(label)
            } else {
                explained(label, "Takes effect in a wider window.", cx)
            }
        };
        let layout = card(cx)
            .child(setting(
                placement("Song list", !self.stacked()),
                segmented(
                    "Song list",
                    &[(true, "Left"), (false, "Right")],
                    p.list_left,
                    cx,
                    |s, left, _, cx| s.set(cx, |p| p.list_left = left),
                ),
            ))
            .child(self.toggle_setting("Maps under the song list", p.maps, |p, v| p.maps = v, cx))
            .child(setting(
                placement("Playback controls", !self.narrow()),
                segmented(
                    "Playback controls",
                    &[(true, "Left"), (false, "Center")],
                    p.controls_left,
                    cx,
                    |s, left, _, cx| s.set(cx, |p| p.controls_left = left),
                ),
            ));
        let blurred = p.blur_style != artwork::BlurStyle::None;
        let appearance = card(cx)
            .children(
                [
                    (
                        "Play videos",
                        p.videos,
                        (|p, v| p.videos = v) as fn(&mut Preferences, bool),
                    ),
                    ("Play storyboards", p.storyboards, |p, v| p.storyboards = v),
                    ("Colors from artwork", p.dynamic, |p, v| p.dynamic = v),
                    ("Song title over artwork", p.caption, |p, v| p.caption = v),
                    ("Unicode titles", p.title_unicode, |p, v| {
                        p.title_unicode = v
                    }),
                    ("Unicode artists", p.artist_unicode, |p, v| {
                        p.artist_unicode = v
                    }),
                ]
                .map(|(label, value, set)| self.toggle_setting(label, value, set, cx)),
            )
            .child(self.slider(range!("Dim background", 0. to 100. "%" by 1., dim), cx))
            .child(self.choice(
                "Blur background",
                artwork::BlurStyle::ALL,
                p.blur_style,
                |p, v| p.blur_style = v,
                cx,
            ))
            .when(p.blur_style == artwork::BlurStyle::Directional, |d| {
                d.child(self.choice(
                    "Blur direction",
                    artwork::Direction::ALL,
                    p.direction,
                    |p, v| p.direction = v,
                    cx,
                ))
            })
            .when(blurred, |d| {
                d.child(self.slider(range!("Blur amount", 1. to 24. " px" by 1., blur), cx))
            });
        let panels = card(cx)
            .child(self.toggle_setting(
                "Background behind panels",
                p.see_through,
                |p, v| p.see_through = v,
                cx,
            ))
            .when(p.see_through, |d| {
                d.child(self.slider(
                    range!("Panel opacity", 0. to 100. "%" by 1., panel_opacity),
                    cx,
                ))
            })
            // Solid panels hide the blur.
            .when(p.panel_tint() < 1., |d| {
                d.child(self.slider(range!("Panel blur", 0. to 64. " px" by 1., panel_blur), cx))
            });
        let discord = card(cx)
            .child(self.toggle_setting("Rich Presence", p.discord, |p, v| p.discord = v, cx))
            .when(p.discord, |d| {
                d.child(self.choice(
                    "Unicode names",
                    prefs::DiscordUnicode::ALL,
                    p.discord_unicode,
                    |p, v| p.discord_unicode = v,
                    cx,
                ))
            });
        let advanced = card(cx)
            .child(self.toggle_setting("Debug details", p.debug, |p, v| p.debug = v, cx))
            .child(setting(
                explained("Index cache", crate::debug::file_size(self.cache_bytes), cx),
                small_action("Clear cache", cx, |s, w, cx| {
                    if !s.loading {
                        s.show_popup(Popup::Cache, w, cx);
                    }
                })
                .disabled(self.loading),
            ))
            .child(setting(
                name("Default settings"),
                small_action("Reset", cx, |s, w, cx| s.show_popup(Popup::Reset, w, cx)),
            ));
        col()
            .child(section("Library", self.library_settings(cx)))
            .child(section("Layout", layout))
            .child(section("Appearance", appearance))
            .child(section("Panels", panels))
            .child(section("Discord", discord))
            .child(section(
                "Favorites",
                card(cx).child(self.transfer(false, plural(p.favorites.len(), "song"), cx)),
            ))
            .child(section("Advanced", advanced))
    }

    pub(super) fn settings(&self, cx: &Cx) -> Div {
        // Long rows are hard to follow, so tall windows leave space around them.
        let column = || div().w_full().max_w(r(640.)).mx_auto();
        let vis = self.panel.visualizer;
        let header = column()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(r(4.))
            .py(r(12.))
            .px(r(self.gutter()))
            .child(segmented(
                "Settings",
                &[(false, "General"), (true, "Visualizer")],
                vis,
                cx,
                |s, v, _, _| s.panel.visualizer = v,
            ))
            .child(div().flex_1())
            .child(icon(
                "settings-shortcuts",
                "Keyboard",
                17.,
                "Keyboard shortcuts (?)",
                cx,
                |s, w, cx| s.show_popup(Popup::Shortcuts, w, cx),
            ))
            .child(icon(
                "settings-close",
                "X",
                17.,
                "Close settings",
                cx,
                |s, _, cx| s.set(cx, |p| p.settings_open = false),
            ));
        let rows = if vis {
            self.visual_settings(cx)
        } else {
            self.general(cx)
        };
        col()
            .panel(cx)
            .when(self.fullscreen, |d| d.pb(r(self.transport_inset())))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(("settings-rows", vis as usize))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.panel.scroll[vis as usize])
                            .child(
                                column()
                                    .px(r(self.gutter()))
                                    .pb(r(16.))
                                    .child(rows.gap(r(20.))),
                            ),
                    )
                    .child(self.scrollbar(ScrollTarget::Settings(vis as usize), cx)),
            )
    }
}
