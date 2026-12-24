use super::*;

const SEARCH_HINT: &str = "Search filters: artist, title, source, bpm, length, lastplayed, played, created, submitted, ranked, status, tag. Example: status=r,l length>=120";

impl Music {
    pub(super) fn thumb(
        &mut self,
        index: Option<usize>,
        n: f32,
        playing: bool,
        cx: &mut Cx,
    ) -> Div {
        let t = self.theme();
        let hash = index.and_then(|i| self.songs.get(i)?.background_hash.clone());
        let mut image = None;
        if let Some(hash) = hash {
            if let Some((_, cached)) = self.thumbs.iter().find(|(key, _)| *key == hash) {
                image = cached.clone();
            } else if self.pending.len() < 4
                && let Some(path) = media_path(&self.root, &hash)
                && self.pending.insert(hash.clone())
            {
                let job = cx
                    .background_executor()
                    .spawn(async move { artwork::thumbnail(&path) });
                cx.spawn(async move |this, cx| {
                    let image = job.await;
                    let _ = this.update(cx, |this, cx| {
                        this.pending.remove(&hash);
                        this.thumbs.push_front((hash, image));
                        if this.thumbs.len() > 96
                            && let Some((_, Some(old))) = this.thumbs.pop_back()
                        {
                            cx.drop_image(old, None);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        let fallback = image.is_none();
        row()
            .relative()
            .size(r(n))
            .flex_shrink_0()
            .justify_center()
            .rounded(r(6.))
            .overflow_hidden()
            .bg(gradient(145., t.art_start, t.art_end))
            .when_some(image, |d, img_src| {
                d.child(
                    img(img_src)
                        .size_full()
                        .rounded(r(6.))
                        .object_fit(ObjectFit::Cover),
                )
            })
            .when(fallback, |d| {
                d.text_color(rgb(0xa68caf))
                    .child(glyph("Music2", if n > 40. { 22. } else { 18. }))
            })
            .when(playing, |d| {
                d.child(
                    row()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .gap(r(3.))
                        .bg(rgba(0x1b0c2855))
                        .children(
                            self.motion.bars.map(|height| {
                                div().rounded(r(2.)).bg(t.accent).w(r(3.)).h(r(height))
                            }),
                        ),
                )
            })
    }
    pub(super) fn heart(&self, index: usize, large: bool, cx: &Cx) -> Control {
        let t = self.theme();
        let active = self.prefs.favorites.contains(&self.songs[index].id);
        icon(
            ("favorite", index),
            if active { "HeartFilled" } else { "Heart" },
            if large { 17. } else { 15. },
            cx,
            move |s, _, cx| s.favorite(index, cx),
        )
        .w(r(if large {
            if self.small() { 24. } else { 27. }
        } else if self.width() <= 400. {
            22.
        } else if self.width() <= 1100. {
            20.
        } else {
            24.
        }))
        .h(r(if large && self.small() { 24. } else { 28. }))
        .colors(active, move |d, f| {
            let base = rgb(if large { 0x927e9e } else { 0x6f5c7a });
            d.text_color(mix(base.into(), t.accent, f.selected.max(f.hover)))
                .bg(t.accent.opacity(0.10 * f.hover))
        })
    }
    fn song_row(&mut self, at: usize, cx: &mut Cx) -> Control {
        let t = self.theme();
        let index = self.order[at];
        let current = self.current == Some(index);
        let compact = (self.width() <= 1100. && !self.small()) || self.width() <= 400.;
        let art = self.thumb(
            Some(index),
            if self.width() <= 400. {
                48.
            } else if compact {
                49.
            } else {
                54.
            },
            current && self.playing,
            cx,
        );
        let s = &self.songs[index];
        let title = self.prefs.title(s).to_owned();
        let artist = self.prefs.artist(s).to_owned();
        let selected = self.selected == Some(at);
        button(("song", at), cx, move |s, _, cx| s.play(at, cx))
            .aria_label(format!("{title} by {artist}"))
            .aria_selected(selected)
            .relative()
            .h(r(78.))
            .w_full()
            .gap(r(if self.width() <= 400. {
                10.
            } else if compact {
                9.
            } else if self.width() >= 1550. {
                17.
            } else {
                12.
            }))
            .px(r(if compact { 9. } else { 12. }))
            .py(r(11.))
            .rounded(r(9.))
            .border_1()
            .border_color(transparent_black())
            .bg(t.row)
            .when(current, |d| {
                d.bg(gradient(
                    100.,
                    t.accent.opacity(0.13),
                    t.accent.opacity(0.04),
                ))
                .border_color(t.accent.opacity(0.18))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(r(19.))
                        .bottom(r(19.))
                        .w(r(3.))
                        .rounded_r(r(4.))
                        .bg(t.accent),
                )
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.selected = Some(at);
                    this.anchor = Rc::new(Cell::new(Bounds::new(e.position, Size::default())));
                    this.show_popup(Popup::Song(index), w, cx);
                }),
            )
            .child(art)
            .child(
                col()
                    .flex_1()
                    .self_start()
                    .gap(r(3.))
                    .child(
                        div()
                            .id(("title", index))
                            .tooltip(hint(title.clone()))
                            .truncate()
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .line_height(r(23.))
                            .text_color(if current {
                                t.bright
                            } else {
                                rgb(0xded5e6).into()
                            })
                            .child(title),
                    )
                    .child(
                        div()
                            .id(("artist", index))
                            .tooltip(hint(artist.clone()))
                            .truncate()
                            .line_height(r(24.))
                            .text_color(rgb(0x9c8da9))
                            .child(artist),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(0x9a8aa7))
                    .child(duration(s.duration)),
            )
            .child(self.heart(index, false, cx))
            .map(|d| {
                animate(d, selected, move |d, f| {
                    if current {
                        return d;
                    }
                    d.bg(mix(mix(t.row, t.hover, f.hover), t.selected, f.selected))
                        .border_color(t.accent.opacity(0.24 * f.selected))
                })
            })
    }
    fn trigger(
        &self,
        menu: Popup,
        id: &'static str,
        symbol: &str,
        value: String,
        cx: &Cx,
    ) -> Control {
        let t = self.theme();
        let filtered = match menu {
            Popup::Tags => !self.query.tags.is_empty(),
            Popup::Collections => !self.query.collection.is_empty(),
            _ => false,
        };
        let collection_count = (filtered && menu == Popup::Collections)
            .then(|| self.collections.iter().find(|(name, _)| name == &value))
            .flatten()
            .map(|(_, n)| *n);
        self.popup_button(id, menu, cx)
            .tooltip(hint(value.clone()))
            .aria_label(match menu {
                Popup::Tags => "Filter by tag",
                Popup::Collections => "Filter by collection",
                _ => "Sort songs",
            })
            .min_w_0()
            .flex_shrink(1.)
            .h(r(28.))
            .gap(r(if self.width() <= 400. || menu == Popup::Sort {
                5.
            } else {
                7.
            }))
            .when(menu != Popup::Sort, |d| d.pr(r(5.)))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!symbol.is_empty(), |d| {
                d.child(glyph(symbol, if menu == Popup::Tags { 13. } else { 16. }))
            })
            .child(div().min_w_0().truncate().child(value))
            .when_some(collection_count, |d, n| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(0xcfa4c0))
                        .bg(t.accent.opacity(0.07))
                        .rounded(r(4.))
                        .px(r(4.))
                        .child(count(n)),
                )
            })
            .map(|d| {
                animate(d, self.popup == Some(menu), move |d, f| {
                    let base = rgb(if menu == Popup::Sort {
                        0xbaadc7
                    } else {
                        0x9d8fa9
                    });
                    let color = if filtered {
                        t.text
                    } else {
                        mix(base.into(), rgb(0xead7e9).into(), f.hover.max(f.selected))
                    };
                    d.text_color(color).child(chevron(12., f.selected, color))
                })
            })
    }
    pub(super) fn list(&self, w: &Window, cx: &Cx) -> Div {
        let p = &self.prefs;
        let q = &self.query;
        let t = self.theme();
        let small = self.small();
        let short = small || self.height() <= 760.;
        let favorites = q.favorites.is_some();
        let filtered =
            !q.search.is_empty() || !q.tags.is_empty() || !q.collection.is_empty() || favorites;
        let current_sort = SORTS
            .iter()
            .find(|(k, _)| *k == p.sort)
            .unwrap_or(&SORTS[0])
            .1;
        let tag = match q.tags.len() {
            0 => "All tags".into(),
            1 => q.tags[0].clone(),
            n => format!("{n} tags"),
        };
        let collection = if q.collection.is_empty() {
            "All collections".to_owned()
        } else {
            q.collection.clone()
        };
        let active = if !q.tags.is_empty() {
            format!("#{}", q.tags.join(if q.tag_all { " + #" } else { " or #" }))
        } else if !q.collection.is_empty() {
            q.collection.clone()
        } else if favorites {
            "Your favorites".to_string()
        } else {
            format!("“{}”", q.search)
        };
        let body = if let Some(error) = &self.load_error {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(r(10.))
                .text_color(rgb(0x9987a7))
                .text_center()
                .child(glyph("CircleAlert", 35.))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xeadfee))
                        .child("Let’s find your music"),
                )
                .child(error.clone())
                .child(
                    button("choose-osu", cx, |s, _, cx| s.choose_folder(cx))
                        .p(r(12.))
                        .gap(r(8.))
                        .bg(t.accent)
                        .text_color(rgb(0x2c1424))
                        .child(glyph("FolderOpen", 16.))
                        .child("Choose osu! folder"),
                )
                .child(button("retry", cx, |s, _, cx| s.reload(cx)).child("Try again"))
                .into_any_element()
        } else if self.order.is_empty() {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(r(8.))
                .text_color(rgb(0x9987a7))
                .when(!self.loading, |d| {
                    d.child(div().font_weight(FontWeight::BOLD).child("No songs found"))
                        .child("Try another search or filter.")
                })
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .pr(r(12.))
                .child(
                    uniform_list(
                        "songs",
                        self.order.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|i| this.song_row(i, cx)).collect()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .child(self.scrollbar(ScrollTarget::Library, cx))
                .into_any_element()
        };
        let search = row()
            .gap(r(8.))
            .flex_shrink_0()
            .child(
                row()
                    .id("search-field")
                    .tooltip(hint(SEARCH_HINT))
                    .flex_1()
                    .min_w_0()
                    .h(r(42.))
                    .bg(t.subtle)
                    .border_1()
                    .border_color(if self.search.focus_handle(cx).is_focused(w) {
                        t.accent
                    } else {
                        t.border
                    })
                    .rounded(r(8.))
                    .px(r(12.))
                    .gap(r(10.))
                    .text_color(rgb(0x82788e))
                    .child(glyph("Search", 15.))
                    .child(self.search.clone())
                    .when(q.search.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(0x746a80))
                                .rounded(r(4.))
                                .bg(rgba(0xffffff04))
                                .border_1()
                                .border_color(t.border)
                                .px(r(5.))
                                .py(r(2.))
                                .child("Ctrl F"),
                        )
                    })
                    .when(!q.search.is_empty(), |d| {
                        d.child(
                            icon("clear-search", "X", 15., cx, |s, w, cx| {
                                s.search.update(cx, |input, cx| input.reset(w, cx))
                            })
                            .aria_label("Clear search")
                            .size(r(19.)),
                        )
                    }),
            )
            .child(
                row()
                    .size(r(32.))
                    .rounded(r(8.))
                    .border_1()
                    .border_color(rgba(0xffffff0b))
                    .justify_center()
                    .when(self.loading, |d| {
                        d.opacity(0.35).child(
                            svg()
                                .size(r(17.))
                                .path("RefreshCw.svg")
                                .text_color(rgb(0x9690a3))
                                .with_timed_transformation(TimedTransformation::rotation(
                                    Duration::from_millis(1500),
                                    Transformation::default(),
                                )),
                        )
                    })
                    .when(!self.loading, |d| {
                        d.child(
                            icon("refresh", "RefreshCw", 17., cx, |s, _, cx| s.reload(cx))
                                .size_full()
                                .rounded(r(8.)),
                        )
                    }),
            );
        let tabs = row()
            .flex_shrink_0()
            .mt(r(if short { 10. } else { 17. }))
            .gap(r(25.))
            .when(small, |d| d.justify_between().gap_0())
            .border_b_1()
            .border_color(t.border)
            .child(
                tab("All songs", "Music2", !favorites, t, cx, |s, _, cx| {
                    s.query.favorites = None;
                    s.requery(false, cx);
                })
                .when(small, |s| s.px(r(6.))),
            )
            .child(
                tab("Favorites", "Heart", favorites, t, cx, |s, _, cx| {
                    s.query.favorites = Some(Default::default());
                    s.requery(false, cx);
                })
                .when(small, |s| s.px(r(6.)))
                .when(!p.favorites.is_empty(), |d| {
                    d.child(
                        div()
                            .px(r(4.))
                            .bg(t.accent.opacity(0.08))
                            .rounded(r(3.))
                            .child(count(p.favorites.len())),
                    )
                }),
            );
        let filters = row()
            .flex_shrink_0()
            .gap(r(8.))
            .justify_between()
            .pt(r(if short { 10. } else { 15. }))
            .pb(r(if short { 9. } else { 12. }))
            .child(
                self.trigger(Popup::Tags, "tags", "Tag", tag, cx)
                    .max_w(relative(0.32)),
            )
            .child(
                row().min_w_0().flex_auto().justify_center().child(
                    self.trigger(
                        Popup::Collections,
                        "collection",
                        "FolderHeart",
                        collection,
                        cx,
                    )
                    .max_w_full(),
                ),
            )
            .child(
                row()
                    .gap(r(5.))
                    .flex_shrink_0()
                    .text_color(rgb(0x82748e))
                    .when(self.width() >= 360., |d| d.child("Sort by"))
                    .child(
                        self.trigger(Popup::Sort, "sort", "", current_sort.into(), cx)
                            .max_w(r(115.)),
                    )
                    .child(
                        icon(
                            "direction",
                            if p.descending {
                                "ArrowDownWideNarrow"
                            } else {
                                "ArrowUpWideNarrow"
                            },
                            16.,
                            cx,
                            |s, _, cx| {
                                s.prefs.descending = !s.prefs.descending;
                                s.requery(false, cx);
                                s.changed(cx);
                            },
                        )
                        .ml(r(3.))
                        .text_color(rgb(0x8d779e))
                        .size(r(25.)),
                    ),
            );
        col()
            .when(!small, |s| {
                s.w(r(self.panel_width(true, p.list_width)))
                    .flex_shrink_0()
                    .h_full()
                    .bg(t.list)
                    .px(r(27.))
                    .pt(r(10.))
                    .border_color(t.border)
                    .when(p.list_left, |s| s.border_r_1())
                    .when(!p.list_left, |s| s.border_l_1())
            })
            .when(small, |d| d.flex_1().w_full())
            .when(self.fullscreen, |d| {
                d.pb(r(self.transport_height() * self.motion.transport.fraction))
            })
            .child(search)
            .child(tabs)
            .child(filters)
            .when(filtered, |d| {
                d.child(
                    row()
                        .flex_shrink_0()
                        .gap(r(8.))
                        .mb(r(8.))
                        .px(r(8.))
                        .py(r(5.))
                        .rounded(r(4.))
                        .bg(t.accent.opacity(0.04))
                        .text_color(rgb(0xe0a8c7))
                        .child(div().flex_1().truncate().child(active))
                        .child(
                            button("clear-filters", cx, |s, w, cx| {
                                s.search.update(cx, |i, cx| i.reset(w, cx));
                                s.query = Query {
                                    tag_all: true,
                                    ..Default::default()
                                };
                                s.requery(false, cx);
                            })
                            .gap(r(5.))
                            .p(r(3.))
                            .text_color(rgb(0xbd8da7))
                            .child("Clear filters")
                            .child(glyph("X", 12.)),
                        ),
                )
            })
            .child(body)
            .child(
                row()
                    .flex_shrink_0()
                    .gap(r(7.))
                    .mt(r(if small { 5. } else { 9. }))
                    .h(r(if small { 33. } else { 43. }))
                    .border_t_1()
                    .border_color(t.border)
                    .text_color(rgb(0x7c6d88))
                    .child(div().rounded_full().size(r(4.)).bg(rgb(0xaa7b97)))
                    .child(if self.loading {
                        format!(
                            "{} songs loaded",
                            count(self.progress.load(Ordering::Relaxed))
                        )
                    } else {
                        format!(
                            "{} songs {}",
                            count(self.order.len()),
                            if filtered {
                                "found"
                            } else {
                                "in your song list"
                            }
                        )
                    }),
            )
    }
}
