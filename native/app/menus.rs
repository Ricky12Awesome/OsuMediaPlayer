use super::*;
mod song;
pub(super) use song::Submenu;

const ROW: f32 = 32.;

/// The searchable tag and collection menus.
pub(super) struct Facets {
    pub input: Entity<TextInput>,
    text: String,
    /// The matching rows, as positions in the full list.
    rows: Vec<usize>,
    pub scroll: UniformListScrollHandle,
}

impl Facets {
    pub fn new(cx: &mut Cx) -> Self {
        let input = cx.new(|cx| TextInput::new("Search", cx));
        cx.observe(&input, |this, input, cx| {
            if this.facets.text != input.read(cx).content.as_ref() {
                this.filter_facets(cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            input,
            text: String::new(),
            rows: vec![],
            scroll: Default::default(),
        }
    }
}

fn facet_controls_height(tags: bool) -> f32 {
    // Border and padding, search, match switch, All row, and two-line footer.
    14. + 39. + if tags { 40. } else { 0. } + ROW + 4. + 60.
}

fn fit(start: f32, length: f32, available: f32, margin: f32) -> f32 {
    start.clamp(margin, (available - length - margin).max(margin))
}

fn popover(id: &'static str, t: Theme) -> Stateful<Div> {
    col()
        .id(id)
        .occlude()
        .border_1()
        .border_color(t.border)
        .rounded(r(10.))
        .bg(t.raised)
        .text_color(t.text)
        .shadow(floating())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
}

// The trigger owns the anchor while its popup is open. Option clicks and
// pointer movements inside the popup must never relocate it.
impl Music {
    pub(super) fn popup_button(
        &self,
        id: impl Into<ElementId>,
        kind: Popup,
        cx: &Cx,
    ) -> Stateful<Div> {
        let open = self.popup == Some(kind);
        let anchor = if open {
            self.anchor.clone()
        } else {
            Rc::default()
        };
        let bounds = anchor.clone();
        let owner = cx.entity_id();
        button(id, cx, move |s, w, cx| {
            s.anchor = anchor.clone();
            s.show_popup(kind, w, cx);
        })
        .relative()
        .child(
            canvas(
                move |b, w, _| {
                    if bounds.replace(b) != b && open {
                        w.on_next_frame(move |_, cx| cx.notify(owner));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    pub(super) fn option_cursor(&self, option: Control, position: usize, cx: &Cx) -> Control {
        option
            .highlighted(self.cursor == position)
            .on_mouse_move(cx.listener(move |s, _, _, cx| {
                if s.cursor != position {
                    s.cursor = position;
                    cx.notify();
                }
            }))
    }

    fn facet_height(&self, tags: bool) -> f32 {
        let b = self.anchor.get();
        let below = self.height() - f32::from(b.bottom()) / self.zoom;
        let above = f32::from(b.top()) / self.zoom;
        let chrome = facet_controls_height(tags);
        let wanted = ROW * self.facets.rows.len().clamp(1, 8) as f32;
        wanted.min(above.max(below) - chrome - 18.).max(ROW)
    }
}

pub(super) fn option(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    t: Theme,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = button(id, cx, action)
        .w_full()
        .justify_start()
        .gap(r(8.))
        .h(r(ROW))
        .px(r(9.))
        .font_weight(FontWeight::SEMIBOLD)
        .aria_selected(active)
        .child(div().flex_1().min_w_0().truncate().child(label.into()));
    animate(d, active, move |d, f| {
        let normal = mix(t.dim, t.pale, f.hover);
        let hover = (0.1 * f.hover).max(0.17 * f.press);
        let selected = 0.05 + 0.13 * f.hover;
        d.text_color(mix(normal, t.bright, f.selected))
            .bg(t.accent.opacity(hover + (selected - hover) * f.selected))
            .when(active, |s| {
                s.child(
                    row()
                        .flex_shrink_0()
                        .text_color(t.accent)
                        .child(glyph("Check", 13.)),
                )
            })
    })
}

impl Music {
    pub(super) fn choose_folder(&mut self, cx: &mut Cx) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose osu! folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                let _ = this.update(cx, |this, cx| {
                    this.prefs.path = Some(path);
                    this.reload(cx);
                });
            }
        })
        .detach();
    }
    pub(super) fn show_popup(&mut self, menu: Popup, w: &mut Window, cx: &mut Cx) {
        self.popup = Some(menu);
        self.submenu = None;
        self.cursor = 0;
        if matches!(menu, Popup::Picker(_)) {
            self.cursor = self.panel.picker.as_ref().map_or(0, |p| p.selected);
        }
        if menu == Popup::Shortcuts {
            self.shortcuts_scroll.set_offset(point(px(0.), px(0.)));
        }
        if let Popup::Color(i) = menu {
            self.start_color(i);
        }
        if matches!(menu, Popup::Tags | Popup::Collections) {
            self.facets.input.update(cx, |i, cx| {
                i.reset(w, cx);
                i.placeholder = if menu == Popup::Tags {
                    "Search tags…"
                } else {
                    "Search collections…"
                }
                .into();
            });
            self.filter_facets(cx);
            let selected = if menu == Popup::Tags {
                self.tags
                    .iter()
                    .position(|(n, _)| self.query.tags.contains(n))
            } else {
                self.collections
                    .iter()
                    .position(|(n, _)| n == &self.query.collection)
            };
            if let Some(at) = selected {
                self.cursor = at + 1;
                self.facets
                    .scroll
                    .scroll_to_item(at, ScrollStrategy::Nearest);
            }
            self.facets.input.update(cx, |i, cx| i.focus(w, cx));
        }
        if menu == Popup::Sort {
            self.cursor = Sort::ALL
                .iter()
                .position(|(id, _)| *id == self.prefs.sort)
                .unwrap_or_default();
        }
        cx.notify();
    }
    pub(super) fn filter_facets(&mut self, cx: &Cx) {
        self.facets.text = self.facets.input.read(cx).content.to_string();
        let text = query::norm(&self.facets.text);
        let terms: Vec<_> = text.split_whitespace().collect();
        let rows = if self.popup == Some(Popup::Tags) {
            &self.tags
        } else {
            &self.collections
        };
        self.facets.rows = (0..rows.len())
            .filter(|i| {
                terms.is_empty() || {
                    let s = query::norm(&rows[*i].0);
                    terms.iter().all(|term| s.contains(term))
                }
            })
            .collect();
        self.cursor = 0;
        self.facets.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
    fn select_facet(&mut self, at: Option<usize>, w: &mut Window, cx: &mut Cx) {
        if self.popup == Some(Popup::Tags) {
            if let Some(at) = at {
                let name = &self.tags[at].0;
                if self.query.tags.contains(name) {
                    self.query.tags.retain(|s| s != name);
                } else {
                    self.query.tags.push(name.clone());
                }
            } else {
                self.query.tags.clear();
            }
            self.cursor = at
                .and_then(|i| self.facets.rows.iter().position(|row| *row == i))
                .map_or(0, |p| p + 1);
            w.focus(&self.facets.input.focus_handle(cx), cx);
        } else {
            self.query.collection = at
                .map(|i| self.collections[i].0.clone())
                .unwrap_or_default();
            self.popup = None;
            w.focus(&self.focus, cx);
        }
        self.requery(false, cx);
    }
    fn sort(&mut self, at: usize, cx: &mut Cx) {
        self.prefs.sort = Sort::ALL[at].0;
        self.prefs.descending = self.prefs.sort.starts_descending();
        self.popup = None;
        self.requery(false, cx);
        self.changed(cx);
    }
    pub(super) fn popup_key(&mut self, key: &str, w: &mut Window, cx: &mut Cx) -> bool {
        let n = match self.popup {
            Some(Popup::Sort) => Sort::ALL.len(),
            Some(Popup::Tags | Popup::Collections) => {
                let last = self.facets.rows.len();
                let pos = self.cursor;
                let page =
                    (self.facet_height(self.popup == Some(Popup::Tags)) / ROW).floor() as usize;
                match key {
                    "down" => self.cursor = (pos + 1).min(last),
                    "up" => self.cursor = pos.saturating_sub(1),
                    "pagedown" => self.cursor = (pos + page).min(last),
                    "pageup" => self.cursor = pos.saturating_sub(page),
                    "enter" => self.select_facet(
                        pos.checked_sub(1)
                            .and_then(|p| self.facets.rows.get(p))
                            .copied(),
                        w,
                        cx,
                    ),
                    _ => return false,
                }
                self.facets
                    .scroll
                    .scroll_to_item(self.cursor.saturating_sub(1), ScrollStrategy::Nearest);
                cx.notify();
                return true;
            }
            Some(Popup::Picker(_)) => self.panel.picker.as_ref().map_or(0, |p| p.labels.len()),
            Some(Popup::Song(index)) => {
                if key == "right" {
                    self.submenu = Some(Submenu::Copy);
                }
                if key == "left" {
                    self.submenu = None;
                }
                if key == "enter" && self.submenu.is_none() {
                    self.queue.pending.push_back(index);
                    self.popup = None;
                }
                cx.notify();
                return true;
            }
            _ => return false,
        };
        if n == 0 {
            return false;
        }
        match key {
            "down" => self.cursor = (self.cursor + 1).min(n - 1),
            "up" => self.cursor = self.cursor.saturating_sub(1),
            "home" => self.cursor = 0,
            "end" => self.cursor = n - 1,
            "enter" | "space" => match self.popup {
                Some(Popup::Sort) => self.sort(self.cursor, cx),
                Some(Popup::Picker(_)) => self.pick(self.cursor, cx),
                _ => return false,
            },
            _ => return false,
        }
        cx.notify();
        true
    }
    fn facet_menu(&self, tags: bool, height: f32, cx: &Cx) -> Div {
        let t = self.theme();
        let all = if tags {
            self.query.tags.is_empty()
        } else {
            self.query.collection.is_empty()
        };
        col()
            .flex_shrink_0()
            .child(
                row()
                    .h(r(33.))
                    .mb(r(6.))
                    .gap(r(7.))
                    .rounded(r(5.))
                    .px(r(8.))
                    .bg(t.field)
                    .text_color(t.faint)
                    .border_1()
                    .border_color(t.accent)
                    .child(glyph("Search", 14.))
                    .child(self.facets.input.clone())
                    .when(!self.facets.text.is_empty(), |d| {
                        d.child(
                            icon("clear-facet", "X", 13., "Clear search", cx, |s, w, cx| {
                                s.facets.input.update(cx, |i, cx| {
                                    i.reset(w, cx);
                                    i.focus(w, cx);
                                })
                            })
                            .text_color(t.dim)
                            .w(r(18.))
                            .h(r(20.)),
                        )
                    }),
            )
            .when(tags, |d| {
                d.child(
                    row()
                        .px(r(5.))
                        .h(r(34.))
                        .mb(r(6.))
                        .text_color(t.dim)
                        .child(div().flex_1().child("Match tags"))
                        .child(segmented(
                            "Match",
                            &[(true, "All"), (false, "Any")],
                            self.query.tag_all,
                            cx,
                            |s, all, w, cx| {
                                s.query.tag_all = all;
                                w.focus(&s.facets.input.focus_handle(cx), cx);
                                s.requery(false, cx);
                            },
                        )),
                )
            })
            .child(
                self.option_cursor(
                    option(
                        "all-facets",
                        if tags { "All tags" } else { "All collections" },
                        all,
                        t,
                        cx,
                        |s, w, cx| s.select_facet(None, w, cx),
                    ),
                    0,
                    cx,
                )
                .rounded_b_none()
                .mb(r(4.))
                .border_b_1()
                .border_color(t.border),
            )
            .child(if self.facets.rows.is_empty() {
                row()
                    .h(r(height))
                    .justify_center()
                    .text_color(t.dim)
                    .child("No matching filters")
            } else {
                div()
                    .relative()
                    .pr(r(5.))
                    .child(
                        uniform_list(
                            "facet-options",
                            self.facets.rows.len(),
                            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                                let items = if tags { &s.tags } else { &s.collections };
                                range
                                    .map(|at| {
                                        let i = s.facets.rows[at];
                                        let (value, n) = &items[i];
                                        let selected = if tags {
                                            s.query.tags.contains(value)
                                        } else {
                                            s.query.collection == *value
                                        };
                                        s.option_cursor(
                                            option(
                                                ("facet", i),
                                                value.clone(),
                                                selected,
                                                t,
                                                cx,
                                                move |s, w, cx| s.select_facet(Some(i), w, cx),
                                            ),
                                            at + 1,
                                            cx,
                                        )
                                        .tooltip(hint(value.clone()))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(t.faint)
                                                .child(count(*n)),
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.facets.scroll)
                        .h(r(height)),
                    )
                    .child(self.scrollbar(ScrollTarget::Facets, cx))
            })
            .child(
                row()
                    .mt(r(5.))
                    .pt(r(9.))
                    .pb(r(1.))
                    .gap(r(if tags { 10. } else { 6. }))
                    .px(r(4.))
                    .border_t_1()
                    .border_color(t.border)
                    .text_color(t.faint)
                    .justify_between()
                    .items_start()
                    .child(div().min_w_0().flex_shrink(1.).child(format!(
                        "{} {}",
                        count(self.facets.rows.len()),
                        if self.facets.text.is_empty() {
                            "available"
                        } else {
                            "matches"
                        }
                    )))
                    .child(div().min_w_0().flex_shrink(1.).child(if tags {
                        "Click to select · Enter"
                    } else {
                        "↑↓ · Enter to select"
                    })),
            )
    }
    fn queue_menu(&self, cx: &Cx) -> Div {
        col()
            .child(
                row()
                    .justify_between()
                    .px(r(9.))
                    .py(r(6.))
                    .child(div().font_weight(FontWeight::BOLD).child("Up next"))
                    .child(
                        text_button("Clear queue", cx, |s, _, _| s.queue.pending.clear())
                            .disabled(self.queue.pending.is_empty()),
                    ),
            )
            .when(self.queue.pending.is_empty(), |d| {
                d.child(
                    div()
                        .p(r(10.))
                        .text_color(theme(cx).dim)
                        .child("Right-click a song and choose Add to queue."),
                )
            })
            .child(
                uniform_list(
                    "pending",
                    self.queue.pending.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let song = &s.songs[s.queue.pending[i]];
                                row()
                                    .w_full()
                                    .h(r(58.))
                                    .px(r(9.))
                                    .gap(r(8.))
                                    .border_t_1()
                                    .border_color(s.theme().border)
                                    .child(
                                        col()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(s.prefs.title(song).to_string()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_color(theme(cx).dim)
                                                    .child(s.prefs.artist(song).to_string()),
                                            ),
                                    )
                                    .child(icon(
                                        ("remove", i),
                                        "X",
                                        16.,
                                        "Remove from queue",
                                        cx,
                                        move |s, _, _| {
                                            s.queue.pending.remove(i);
                                        },
                                    ))
                            })
                            .collect()
                    }),
                )
                .h(r(58. * self.queue.pending.len().min(6) as f32)),
            )
    }
    fn modal(&self, kind: Popup, cx: &Cx) -> Div {
        let t = self.theme();
        let shortcuts = kind == Popup::Shortcuts;
        let reset = kind == Popup::Reset;
        let title = if shortcuts {
            "Keyboard shortcuts"
        } else if reset {
            "Reset settings to defaults?"
        } else {
            "Delete index cache?"
        };
        if shortcuts {
            return col()
                .p(r(20.))
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .text_size(r(23.))
                                .line_height(r(29.))
                                .font_weight(FontWeight::BLACK)
                                .child(title),
                        )
                        .child(icon("close-dialog", "X", 18., "Close", cx, |s, _, _| {
                            s.popup = None
                        })),
                )
                .flex_shrink_0()
                .gap_0()
                .child(div().h(r(24.)))
                .children(interaction::SHORTCUTS.iter().map(|(name, key)| {
                    row()
                        .flex_shrink_0()
                        .h(r(55.))
                        .justify_between()
                        .border_b_1()
                        .border_color(t.border)
                        .text_color(t.dim)
                        .child(*name)
                        .child(
                            div()
                                .bg(t.field)
                                .text_color(t.text)
                                .px(r(7.))
                                .py(r(4.))
                                .border_1()
                                .border_color(t.border)
                                .rounded(r(4.))
                                .child(*key),
                        )
                }));
        }
        let message = if reset {
            "Playback, layout, appearance, and sorting preferences will be restored. Your song list folder, favorites, and cached files will be kept."
        } else {
            "The song list index will be rebuilt from your osu!lazer files the next time you refresh."
        };
        let symbol = if reset { "RefreshCw" } else { "Trash2" };
        col()
            .p(r(18.))
            .gap(r(22.))
            .child(
                row()
                    .items_start()
                    .gap(r(13.))
                    .child(
                        row()
                            .flex_shrink_0()
                            .p(r(9.))
                            .rounded(r(9.))
                            .border_1()
                            .border_color(t.danger)
                            .bg(t.danger.opacity(0.2))
                            .text_color(t.text)
                            .child(glyph(symbol, 19.)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(r(7.))
                            .child(
                                div()
                                    .font_weight(FontWeight::BLACK)
                                    .text_size(r(18.))
                                    .line_height(r(25.))
                                    .child(title),
                            )
                            .child(div().text_color(t.dim).line_height(r(25.6)).child(message)),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap(r(8.))
                    .child(action("Cancel", "", cx, |s, _, _| s.popup = None))
                    .child(danger(
                        action(
                            if reset {
                                "Reset settings"
                            } else {
                                "Delete cache"
                            },
                            symbol,
                            cx,
                            move |s, w, cx| {
                                s.popup = None;
                                if reset {
                                    s.set(cx, Preferences::reset);
                                    s.apply_volume();
                                    s.clear_filters(w, cx);
                                } else if let Err(e) =
                                    std::fs::remove_file(library::cache_file(&s.cache))
                                    && e.kind() != std::io::ErrorKind::NotFound
                                {
                                    s.error = Some(e.to_string());
                                } else {
                                    s.cache_bytes = 0;
                                }
                            },
                        ),
                        cx,
                    )),
            )
    }
    pub(super) fn overlay(&self, kind: Popup, cx: &Cx) -> Div {
        let t = self.theme();
        let modal = matches!(kind, Popup::Shortcuts | Popup::Reset | Popup::Cache);
        let dismiss = |this: &mut Self, _: &MouseDownEvent, w: &mut Window, cx: &mut Cx| {
            if this.panel.color.is_some() {
                this.finish_color(true, cx);
            } else {
                this.popup = None;
            }
            w.focus(&this.focus, cx);
            cx.stop_propagation();
            cx.notify();
        };
        let layer = row()
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .justify_center()
            .when(modal, |d| d.bg(black().opacity(0.6)))
            .on_mouse_down(MouseButton::Left, cx.listener(dismiss))
            .when(!modal, |d| {
                d.on_mouse_down(MouseButton::Right, cx.listener(dismiss))
            });
        let trigger = self.anchor.get();
        let trigger_width = f32::from(trigger.size.width) / self.zoom;
        let (width, height, content): (f32, f32, Div) = match kind {
            Popup::Song(index) => return layer.child(self.song_menu(index, cx)),
            Popup::Queue => (352., 0., self.queue_menu(cx)),
            Popup::Tags | Popup::Collections => {
                let tags = kind == Popup::Tags;
                let height = self.facet_height(tags);
                (
                    trigger_width.clamp(250., 340.),
                    height + facet_controls_height(tags),
                    self.facet_menu(tags, height, cx),
                )
            }
            Popup::Sort => (
                trigger_width.clamp(130., 180.),
                ROW * Sort::ALL.len() as f32 + 14.,
                col()
                    .flex_shrink_0()
                    .children(Sort::ALL.iter().enumerate().map(|(i, (id, label))| {
                        self.option_cursor(
                            option(
                                ("sort", i),
                                *label,
                                self.prefs.sort == *id,
                                t,
                                cx,
                                move |s, _, cx| s.sort(i, cx),
                            ),
                            i,
                            cx,
                        )
                    })),
            ),
            Popup::Picker(_) => (
                trigger_width.clamp(150., 230.),
                self.panel.picker.as_ref().map_or(0, |p| p.labels.len()) as f32 * ROW + 14.,
                self.picker_menu(cx).flex_shrink_0(),
            ),
            Popup::Color(index) => (272., 352., self.color_menu(index, cx)),
            Popup::Cache | Popup::Reset => (410., 0., self.modal(kind, cx)),
            Popup::Shortcuts => (470., 0., self.modal(kind, cx)),
        };
        let width = width.min(self.width() - 24.);
        let height = height.min(self.height() - 24.);
        let x = if matches!(kind, Popup::Color(_)) {
            f32::from(trigger.right()) / self.zoom - width
        } else {
            f32::from(trigger.left()) / self.zoom
        };
        let bottom = f32::from(trigger.bottom()) / self.zoom;
        let above = f32::from(trigger.top()) / self.zoom;
        let below = self.height() - bottom;
        let flip = below < height + 18. && above > below;
        let panel = popover("popup", t)
            .w(r(width))
            .max_h(r(self.height() - 24.))
            .when(modal, |d| {
                d.max_h(relative(0.90))
                    .rounded(r(16.))
                    .bg(t.raised)
                    .text_color(t.text)
                    .shadow(vec![BoxShadow {
                        inset: false,
                        color: black().opacity(0.6),
                        offset: point(px(0.), px(25.)),
                        blur_radius: px(60.),
                        spread_radius: px(0.),
                    }])
            })
            .when(!modal && kind != Popup::Queue, |d| {
                d.absolute()
                    .left(r(fit(x, width, self.width(), 12.)))
                    .when(flip, |d| {
                        d.bottom(r(fit(
                            self.height() - above + 6.,
                            height,
                            self.height(),
                            12.,
                        )))
                    })
                    .when(!flip, |d| {
                        d.top(r(fit(bottom + 6., height, self.height(), 12.)))
                    })
            })
            .when(kind == Popup::Queue, |d| {
                d.absolute()
                    .right(r(12.))
                    .bottom(r(self.transport_height() + 8.))
            });
        let panel = if kind == Popup::Shortcuts {
            panel
                .relative()
                .child(
                    col()
                        .id("shortcut-rows")
                        .overflow_y_scroll()
                        .track_scroll(&self.shortcuts_scroll)
                        .p(r(6.))
                        .pr(r(11.))
                        .child(content),
                )
                .child(self.scrollbar(ScrollTarget::Shortcuts, cx))
        } else {
            panel.overflow_y_scroll().p(r(6.)).child(content)
        };
        let panel = if matches!(kind, Popup::Cache | Popup::Reset) {
            panel
                .with_animation("confirm-in", fade(140), |d, f| {
                    d.relative().top(r(4. * (1. - f)))
                })
                .into_any_element()
        } else {
            panel.into_any_element()
        };
        layer.child(panel)
    }
}
