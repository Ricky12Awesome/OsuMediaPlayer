use super::*;

const KEYS: &[(&str, &str)] = &[
    ("Play / pause", "Space"),
    ("Previous song", "A"),
    ("Next song", "D"),
    ("Toggle song list", "Ctrl / ⌘ S"),
    ("Always show bottom bar", "Ctrl / ⌘ E"),
    ("Show / hide title / artist", "Tab"),
    ("Random song", "F2"),
    ("Previous random song", "Shift F2"),
    ("Browse songs", "↑ / ↓"),
    ("Play selected song", "Enter"),
    ("Seek 5 seconds", "← / →"),
    ("Search your song list", "Ctrl / ⌘ F"),
    ("Zoom in", "Ctrl / ⌘ ="),
    ("Zoom out", "Ctrl / ⌘ -"),
    ("Reset zoom", "Ctrl / ⌘ 0"),
    ("Mute / unmute", "M"),
    ("Keyboard shortcuts", "?"),
    ("Fullscreen view", "F11"),
];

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
        .h(r(33.))
        .px(r(9.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().flex_1().truncate().child(label.into()))
        .when(active, |s| {
            s.child(div().text_color(t.accent).child(glyph("Check", 15.)))
        });
    animate(d, active, move |d, f| {
        let normal = mix(rgb(0xba9fc7).into(), t.pale, f.hover);
        let hover = (0.1 * f.hover).max(0.17 * f.press);
        let selected = 0.05 + 0.13 * f.hover;
        d.text_color(mix(normal, t.bright, f.selected))
            .bg(t.accent.opacity(hover + (selected - hover) * f.selected))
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
        self.filter_cursor = 0;
        if menu == Popup::Shortcuts {
            self.shortcuts_scroll.set_offset(point(px(0.), px(0.)));
        }
        if let Popup::Color(i) = menu {
            self.start_color(i);
        }
        if matches!(menu, Popup::Tags | Popup::Collections) {
            self.filter.update(cx, |i, cx| {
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
                self.filter_cursor = at + 1;
                self.filter_scroll
                    .scroll_to_item(at, ScrollStrategy::Nearest);
            }
            self.filter.update(cx, |i, cx| i.focus(w, cx));
        }
        if menu == Popup::Sort {
            self.filter_cursor = SORTS
                .iter()
                .position(|(id, _)| *id == self.prefs.sort)
                .unwrap_or_default();
        }
        cx.notify();
    }
    pub(super) fn filter_facets(&mut self, cx: &Cx) {
        self.filter_text = self.filter.read(cx).content.to_string();
        let text = query::norm(&self.filter_text);
        let terms: Vec<_> = text.split_whitespace().collect();
        let rows = if self.popup == Some(Popup::Tags) {
            &self.tags
        } else {
            &self.collections
        };
        self.filter_indices = (0..rows.len())
            .filter(|i| {
                terms.is_empty() || {
                    let s = query::norm(&rows[*i].0);
                    terms.iter().all(|term| s.contains(term))
                }
            })
            .collect();
        self.filter_cursor = 0;
        self.filter_scroll.scroll_to_item(0, ScrollStrategy::Top);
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
            self.filter_cursor = at
                .and_then(|i| self.filter_indices.iter().position(|row| *row == i))
                .map_or(0, |p| p + 1);
            w.focus(&self.filter.focus_handle(cx), cx);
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
        self.prefs.sort = SORTS[at].0.into();
        self.prefs.descending = matches!(
            SORTS[at].0,
            "added" | "dateAdded" | "dateRanked" | "dateSubmitted" | "lastPlayed"
        );
        self.popup = None;
        self.requery(false, cx);
        self.changed(cx);
    }
    pub(super) fn popup_key(&mut self, key: &str, w: &mut Window, cx: &mut Cx) {
        let n = match self.popup {
            Some(Popup::Sort) => SORTS.len(),
            Some(Popup::Tags | Popup::Collections) => {
                let last = self.filter_indices.len();
                let pos = self.filter_cursor;
                match key {
                    "down" => self.filter_cursor = (pos + 1).min(last),
                    "up" => self.filter_cursor = pos.saturating_sub(1),
                    "pagedown" => self.filter_cursor = (pos + 8).min(last),
                    "pageup" => self.filter_cursor = pos.saturating_sub(8),
                    "enter" => self.select_facet(
                        pos.checked_sub(1)
                            .and_then(|p| self.filter_indices.get(p))
                            .copied(),
                        w,
                        cx,
                    ),
                    _ => return,
                }
                self.filter_scroll.scroll_to_item(
                    self.filter_cursor.saturating_sub(1),
                    ScrollStrategy::Nearest,
                );
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Some(Popup::Picker(name)) => settings::choices(name).len(),
            Some(Popup::Song(index)) => {
                if key == "right" {
                    self.submenu = Some(true);
                }
                if key == "left" {
                    self.submenu = None;
                }
                if key == "enter" && self.submenu.is_none() {
                    self.queue.pending.push_back(index);
                    self.popup = None;
                }
                cx.notify();
                return;
            }
            _ => return,
        };
        if n == 0 {
            return;
        }
        match key {
            "down" => self.filter_cursor = (self.filter_cursor + 1) % n,
            "up" => self.filter_cursor = (self.filter_cursor + n - 1) % n,
            "home" => self.filter_cursor = 0,
            "end" => self.filter_cursor = n - 1,
            "enter" | "space" => match self.popup {
                Some(Popup::Sort) => self.sort(self.filter_cursor, cx),
                Some(Popup::Picker(name)) => self.pick(name, self.filter_cursor, cx),
                _ => return,
            },
            _ => return,
        }
        cx.notify();
    }
    fn facet_menu(&self, tags: bool, cx: &Cx) -> Div {
        let t = self.theme();
        let all = if tags {
            self.query.tags.is_empty()
        } else {
            self.query.collection.is_empty()
        };
        col()
            .child(
                row()
                    .h(r(33.))
                    .gap(r(7.))
                    .rounded(r(5.))
                    .px(r(8.))
                    .bg(t.app)
                    .border_1()
                    .border_color(t.accent)
                    .child(glyph("Search", 14.))
                    .child(self.filter.clone())
                    .when(!self.filter_text.is_empty(), |d| {
                        d.child(
                            icon("clear-facet", "X", 13., cx, |s, w, cx| {
                                s.filter.update(cx, |i, cx| {
                                    i.reset(w, cx);
                                    i.focus(w, cx);
                                })
                            })
                            .size(r(17.)),
                        )
                    }),
            )
            .when(tags, |d| {
                d.child(
                    row()
                        .gap(r(10.))
                        .h(r(39.))
                        .child(div().flex_1().child("Match tags"))
                        .children([("Any", false), ("All", true)].into_iter().map(
                            |(label, all)| {
                                button(label, cx, move |s, w, cx| {
                                    s.query.tag_all = all;
                                    w.focus(&s.filter.focus_handle(cx), cx);
                                    s.requery(false, cx);
                                })
                                .px(r(9.))
                                .py(r(3.))
                                .when(self.query.tag_all == all, |s| {
                                    s.bg(t.accent.opacity(0.15)).text_color(t.bright)
                                })
                                .child(label)
                            },
                        )),
                )
            })
            .child(option(
                "all-facets",
                if tags { "All tags" } else { "All collections" },
                all,
                t,
                cx,
                |s, w, cx| s.select_facet(None, w, cx),
            ))
            .when(self.filter_indices.is_empty(), |d| {
                d.child(div().p(r(10.)).child("No matching filters"))
            })
            .child(
                div()
                    .relative()
                    .child(
                        uniform_list(
                            "facet-options",
                            self.filter_indices.len(),
                            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                                let items = if tags { &s.tags } else { &s.collections };
                                range
                                    .map(|at| {
                                        let i = s.filter_indices[at];
                                        let (value, n) = &items[i];
                                        let selected = if tags {
                                            s.query.tags.contains(value)
                                        } else {
                                            s.query.collection == *value
                                        };
                                        option(
                                            ("facet", i),
                                            value.clone(),
                                            selected,
                                            t,
                                            cx,
                                            move |s, w, cx| s.select_facet(Some(i), w, cx),
                                        )
                                        .highlighted(at + 1 == s.filter_cursor)
                                        .child(count(*n))
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.filter_scroll)
                        .h(r(33. * self.filter_indices.len().min(8) as f32)),
                    )
                    .child(self.scrollbar(ScrollTarget::Facets, cx)),
            )
            .child(
                row()
                    .mt(r(6.))
                    .pt(r(8.))
                    .gap(r(10.))
                    .px(r(4.))
                    .border_t_1()
                    .border_color(t.border)
                    .text_color(rgb(0x927e9e))
                    .child(div().w(r(78.)).child(format!(
                        "{} {}",
                        count(self.filter_indices.len()),
                        if self.filter_text.is_empty() {
                            "available"
                        } else {
                            "matches"
                        }
                    )))
                    .child(div().flex_1().child(if tags {
                        "Click to select · Enter"
                    } else {
                        "↑ ↓ · Enter to select"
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
                        button("clear-queue", cx, |s, _, _| s.queue.pending.clear())
                            .text_color(rgb(0xba9fc7))
                            .child("Clear queue"),
                    ),
            )
            .when(self.queue.pending.is_empty(), |d| {
                d.child(
                    div()
                        .p(r(10.))
                        .text_color(rgb(0xba9fc7))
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
                                                    .text_color(rgb(0xba9fc7))
                                                    .child(s.prefs.artist(song).to_string()),
                                            ),
                                    )
                                    .child(icon(("remove", i), "X", 16., cx, move |s, _, _| {
                                        s.queue.pending.remove(i);
                                    }))
                            })
                            .collect()
                    }),
                )
                .h(r(58. * self.queue.pending.len().min(6) as f32)),
            )
    }
    fn song_menu(&self, index: usize, cx: &Cx) -> Div {
        let t = self.theme();
        let s = &self.songs[index];
        let item = |d: Stateful<Div>, symbol: &str, label: &'static str| {
            d.h(r(32.))
                .justify_start()
                .w_full()
                .gap(r(9.))
                .px(r(9.))
                .text_color(rgb(0xba9fc7))
                .hover(move |s| s.bg(t.accent.opacity(0.1)).text_color(t.pale))
                .child(glyph(symbol, 15.))
                .child(div().flex_1().child(label))
        };
        let mut menu = col()
            .w(r(176.))
            .child(
                item(
                    button("add-queue", cx, move |s, _, _| {
                        s.queue.pending.push_back(index);
                        s.popup = None;
                    }),
                    "ListPlus",
                    "Add to queue",
                )
                .on_hover(cx.listener(|s, hover: &bool, _, cx| {
                    if *hover {
                        s.submenu = None;
                        cx.notify();
                    }
                })),
            )
            .child(div().my(r(5.)).mx(r(3.)).h(px(1.)).bg(t.border));
        for (label, copy) in [("Copy", true), ("Open", false)] {
            menu = menu.child(
                item(
                    button(label, cx, move |s, _, _| s.submenu = Some(copy)),
                    if copy { "Copy" } else { "ExternalLink" },
                    label,
                )
                .on_hover(cx.listener(move |s, hover: &bool, _, cx| {
                    if *hover {
                        s.submenu = Some(copy);
                        cx.notify();
                    }
                }))
                .child(glyph("ChevronRight", 14.)),
            );
        }
        let Some(copy) = self.submenu else {
            return menu;
        };
        let mut sub = col()
            .w(r(194.))
            .border_l_1()
            .border_color(t.border)
            .pl(r(4.));
        if copy {
            for (label, value) in [
                ("Title", Some(s.title.clone())),
                ("Title Unicode", s.title_unicode.clone()),
                ("Artist", Some(s.artist.clone())),
                ("Artist Unicode", s.artist_unicode.clone()),
                ("Online Id", s.online_id.map(|x| x.to_string())),
                ("MD5 Hash", s.md5_hash.clone()),
            ] {
                let enabled = value.is_some();
                sub = sub.child(
                    option(label, label, false, t, cx, move |s, _, cx| {
                        if let Some(value) = &value {
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                            s.popup = None;
                        }
                    })
                    .when(!enabled, |d| d.opacity(0.38)),
                );
            }
        } else {
            let id = s.online_id;
            sub = sub.child(
                option("listing", "Listing", false, t, cx, move |s, _, cx| {
                    if let Some(id) = id {
                        cx.open_url(&format!("https://osu.ppy.sh/beatmapsets/{id}"));
                        s.popup = None;
                    }
                })
                .when(id.is_none(), |d| d.opacity(0.38)),
            );
        }
        for (label, path_label, hash, name) in [
            (
                "Audio",
                "Audio path",
                Some(s.audio_hash.as_str()),
                &s.audio_name,
            ),
            (
                "Background",
                "Background path",
                s.background_hash.as_deref(),
                &s.background_name,
            ),
            (
                "Video",
                "Video path",
                s.video_hash.as_deref(),
                &s.video_name,
            ),
        ] {
            let path = hash.and_then(|hash| media_path(&self.root, hash));
            let enabled = path.is_some();
            let file = path.clone();
            let name = name.clone();
            sub = sub.child(
                option(label, label, false, t, cx, move |s, _, cx| {
                    if let Some(path) = file.clone() {
                        s.popup = None;
                        let name = name.clone();
                        let job = cx.background_executor().spawn(async move {
                            if copy {
                                crate::debug::copy_media(&path, &name)
                            } else {
                                open::that_detached(path).map_err(Into::into)
                            }
                        });
                        cx.spawn(async move |this, cx| {
                            if let Err(error) = job.await {
                                let _ = this.update(cx, |s, cx| {
                                    s.error = Some(error.to_string());
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }
                })
                .when(!enabled, |s| s.opacity(0.38)),
            );
            if copy {
                sub = sub.child(
                    option(path_label, path_label, false, t, cx, move |s, _, cx| {
                        if let Some(path) = &path {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                path.to_string_lossy().into_owned(),
                            ));
                            s.popup = None;
                        }
                    })
                    .when(!enabled, |d| d.opacity(0.38)),
                );
            }
        }
        row()
            .items_start()
            .when(
                self.anchor.x > self.viewport.width - px(430. * self.zoom),
                |d| d.flex_row_reverse(),
            )
            .child(menu)
            .child(sub)
    }
    fn modal(&self, kind: Popup, cx: &Cx) -> Div {
        let t = self.theme();
        let shortcuts = kind == Popup::Shortcuts;
        let reset = kind == Popup::Reset;
        let title = if shortcuts {
            "Keyboard Shortcuts"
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
                                .child(Tracked {
                                    text: title.into(),
                                    spacing: -0.03,
                                    max_width: None,
                                }),
                        )
                        .child(icon("close-dialog", "X", 20., cx, |s, _, _| s.popup = None)),
                )
                .flex_shrink_0()
                .gap_0()
                .child(div().h(r(24.)))
                .children(KEYS.iter().map(|(name, key)| {
                    row()
                        .flex_shrink_0()
                        .h(r(55.))
                        .justify_between()
                        .border_b_1()
                        .border_color(t.border)
                        .text_color(rgb(0xbca5c9))
                        .child(*name)
                        .child(
                            div()
                                .bg(rgb(0x32263c))
                                .text_color(rgb(0xd7afd1))
                                .px(r(7.))
                                .py(r(4.))
                                .border_1()
                                .border_color(rgba(0xffffff0b))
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
                            .border_color(rgba(0xef779155))
                            .bg(rgba(0xbd3f6030))
                            .text_color(rgb(0xffb5c5))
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
                            .child(
                                div()
                                    .text_color(rgb(0x9a85a6))
                                    .line_height(r(25.6))
                                    .child(message),
                            ),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap(r(8.))
                    .child(
                        button("cancel", cx, |s, _, _| s.popup = None)
                            .py(r(10.))
                            .px(r(14.))
                            .border_1()
                            .border_color(rgba(0xffffff10))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_color(rgb(0xc0a8cd))
                            .child("Cancel")
                            .map(|d| {
                                animate(d, false, |d, f| {
                                    d.bg(white().opacity((7. + 6. * f.hover) / 255.))
                                })
                            }),
                    )
                    .child(
                        button("confirm", cx, move |s, w, cx| {
                            s.popup = None;
                            if reset {
                                let video_change = !s.prefs.videos;
                                s.prefs.reset();
                                s.apply_volume();
                                s.reload_art(cx);
                                s.load_debug(cx);
                                s.search.update(cx, |i, cx| i.reset(w, cx));
                                s.query = Query {
                                    tag_all: true,
                                    ..Default::default()
                                };
                                s.requery(false, cx);
                                if video_change {
                                    s.update_video(cx);
                                }
                                s.sync_services();
                                s.changed(cx);
                            } else if let Err(e) =
                                std::fs::remove_file(library::cache_file(&s.cache))
                                && e.kind() != std::io::ErrorKind::NotFound
                            {
                                s.error = Some(e.to_string());
                            } else {
                                s.cache_bytes = 0;
                            }
                        })
                        .py(r(10.))
                        .px(r(14.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(rgb(0xfff4f7))
                        .map(|d| {
                            animate(d, false, |d, f| {
                                d.bg(mix(rgb(0xbd3f60).into(), rgb(0xd45172).into(), f.hover))
                            })
                        })
                        .gap(r(8.))
                        .child(glyph(symbol, 15.))
                        .child(if reset {
                            "Reset settings"
                        } else {
                            "Delete cache"
                        }),
                    ),
            )
    }
    pub(super) fn overlay(&self, kind: Popup, _: &Window, cx: &Cx) -> Div {
        let t = self.theme();
        let (width, height, content): (f32, f32, Div) = match kind {
            Popup::Queue => (352., 420., self.queue_menu(cx)),
            Popup::Tags | Popup::Collections => (
                250.,
                (if kind == Popup::Tags { 188. } else { 148. })
                    + 33. * self.filter_indices.len().min(8) as f32,
                self.facet_menu(kind == Popup::Tags, cx),
            ),
            Popup::Sort => (
                211.,
                410.,
                col().children(SORTS.iter().enumerate().map(|(i, (id, label))| {
                    option(
                        ("sort", i),
                        *label,
                        self.prefs.sort == *id,
                        t,
                        cx,
                        move |s, _, cx| s.sort(i, cx),
                    )
                    .highlighted(i == self.filter_cursor)
                })),
            ),
            Popup::Picker(key) => (
                219.,
                settings::choices(key).len() as f32 * 33. + 16.,
                self.picker_menu(key, cx),
            ),
            Popup::Color(index) => (272., 340., self.color_menu(index, cx)),
            Popup::Song(index) => (
                if self.submenu.is_some() { 386. } else { 190. },
                if self.submenu.is_some() { 415. } else { 115. },
                self.song_menu(index, cx),
            ),
            Popup::Cache | Popup::Reset => (410., 300., self.modal(kind, cx)),
            Popup::Shortcuts => (470., 600., self.modal(kind, cx)),
        };
        let modal = matches!(kind, Popup::Shortcuts | Popup::Reset | Popup::Cache);
        let width = width.min(self.width() - 16.);
        let anchored = matches!(
            kind,
            Popup::Tags | Popup::Collections | Popup::Sort | Popup::Song(_)
        );
        let offset = if matches!(kind, Popup::Song(_))
            && self.submenu.is_some()
            && self.anchor.x > self.viewport.width - px(430. * self.zoom)
        {
            196.
        } else if anchored {
            0.
        } else {
            24.
        };
        let x = (f32::from(self.anchor.x) / self.zoom - offset)
            .clamp(8., (self.width() - width - 8.).max(8.));
        let top = f32::from(self.anchor.y) / self.zoom + if anchored { 0. } else { 14. };
        let top = if top + height > self.height() - 12. && top > self.height() * 0.5 {
            top - height - 40.
        } else {
            top
        };
        let y = top.clamp(8., (self.height() - height - 8.).max(8.));
        let panel = col()
            .id("popup")
            .occlude()
            .w(r(width))
            .max_h(relative(0.90))
            .border_1()
            .border_color(t.border)
            .rounded(r(if modal { 16. } else { 10. }))
            .shadow_xl()
            .bg(gradient(145., t.option, t.transport))
            .when(modal, |d| {
                d.bg(t.transport)
                    .text_color(rgb(0xeaddf0))
                    .shadow(vec![BoxShadow {
                        inset: false,
                        color: black().opacity(0.6),
                        offset: point(px(0.), px(25.)),
                        blur_radius: px(60.),
                        spread_radius: px(0.),
                    }])
            })
            .when(!modal && kind != Popup::Queue, |d| {
                d.absolute().left(r(x)).top(r(y))
            })
            .when(kind == Popup::Queue, |d| {
                d.absolute()
                    .right(r(12.))
                    .bottom(r(if self.width() <= 520. { 128. } else { 80. }))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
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
        row()
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .justify_center()
            .when(modal, |d| d.bg(rgba(0x0c0717b5)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    if this.color_draft.is_some() {
                        this.finish_color(true, cx);
                    } else {
                        this.popup = None;
                    }
                    w.focus(&this.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(panel)
    }
}
