//! The song list with its search field and filters.
use super::*;

/// The height of one song. Every row is the same, so the list can be virtualized.
pub(super) const ROW: f32 = 60.;
const ART: f32 = 44.;

/// Decoded thumbnails, most recently shown first.
#[derive(Default)]
pub(super) struct Thumbs {
    loaded: Vec<(String, Option<Arc<RenderImage>>)>,
    pub pending: HashSet<String>,
}

impl Thumbs {
    /// How many to keep besides the rows on screen, which are never evicted.
    const SPARE: usize = 112;
    const CONCURRENT: usize = 4;

    fn get(&mut self, hash: &str) -> Option<Option<Arc<RenderImage>>> {
        let at = self.loaded.iter().position(|(key, _)| key == hash)?;
        self.loaded[..=at].rotate_right(1);
        Some(self.loaded[0].1.clone())
    }
    /// Reserves a decode, unless this one is running or enough others are.
    fn begin(&mut self, hash: &str) -> bool {
        self.pending.len() < Self::CONCURRENT && self.pending.insert(hash.to_owned())
    }
    /// Stores a finished decode and returns the image it displaced.
    fn finish(
        &mut self,
        hash: String,
        image: Option<Arc<RenderImage>>,
        visible: usize,
    ) -> Option<Arc<RenderImage>> {
        self.pending.remove(&hash);
        self.loaded.insert(0, (hash, image));
        (self.loaded.len() > visible + Self::SPARE)
            .then(|| self.loaded.pop()?.1)
            .flatten()
    }
}

const SEARCH_HINT: &str = "Finds songs and their maps. Filter with artist, title, source, diff, stars, bpm, length, lastplayed, played, created, submitted, ranked, status or tag. For example: diff=insane stars>=5 length>=120";

impl Music {
    fn thumbnail(&mut self, index: usize, cx: &mut Cx) -> Option<Arc<RenderImage>> {
        let background = self.prefs.background(self.songs.get(index)?)?;
        let hash = background.hash.clone();
        if let Some(image) = self.thumbs.get(&hash) {
            return image;
        }
        let path = media_path(&self.root, &hash)?;
        if self.thumbs.begin(&hash) {
            let job = cx
                .background_executor()
                .spawn(async move { artwork::thumbnail(&path) });
            cx.spawn(async move |this, cx| {
                let image = job.await;
                let _ = this.update(cx, |this, cx| {
                    let visible = (this.height() / ROW) as usize;
                    if let Some(old) = this.thumbs.finish(hash, image, visible) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        None
    }

    /// A song's artwork, with an equalizer over it while the song plays.
    pub(super) fn thumb(
        &mut self,
        index: Option<usize>,
        n: f32,
        playing: bool,
        cx: &mut Cx,
    ) -> Div {
        let t = theme(cx);
        let image = index.and_then(|index| self.thumbnail(index, cx));
        let art = row()
            .relative()
            .size(r(n))
            .flex_shrink_0()
            .justify_center()
            .rounded(r(8.))
            .overflow_hidden()
            .bg(gradient(145., t.art[0], t.art[1]));
        match image {
            Some(image) => art.child(
                img(image)
                    .size_full()
                    .rounded(r(8.))
                    .object_fit(ObjectFit::Cover),
            ),
            None => art
                .text_color(white().opacity(0.55))
                .child(glyph("Music2", n * 0.4)),
        }
        .when(playing, |d| {
            d.child(
                row()
                    .absolute()
                    .inset_0()
                    .justify_center()
                    .gap(r(3.))
                    .rounded(r(8.))
                    .bg(black().opacity(0.5))
                    .children(
                        self.motion
                            .bars
                            .map(|height| div().rounded(r(2.)).bg(white()).w(r(3.)).h(r(height))),
                    ),
            )
        })
    }

    pub(super) fn heart(&self, index: Option<usize>, cx: &Cx) -> Control {
        let t = theme(cx);
        let active = index
            .and_then(|i| self.songs.get(i))
            .is_some_and(|song| self.prefs.favorites.contains(&song.id));
        let (symbol, label) = if active {
            ("HeartFilled", "Remove from favorites")
        } else {
            ("Heart", "Add to favorites")
        };
        icon(
            ("favorite", index.unwrap_or(usize::MAX)),
            symbol,
            16.,
            label,
            cx,
            move |s, _, cx| {
                if let Some(index) = index {
                    s.favorite(index, cx)
                }
            },
        )
        .disabled(index.is_none())
        .colors(active, move |d, f| {
            d.text_color(mix(t.faint, t.accent, f.selected.max(f.hover)))
        })
    }

    fn song_row(&mut self, at: usize, cx: &mut Cx) -> Control {
        let t = theme(cx);
        let index = self.order[at];
        let current = self.current == Some(index);
        let selected = self.selected == Some(at);
        let favorite = self.prefs.favorites.contains(&self.songs[index].id);
        let art = self.thumb(Some(index), ART, current && self.playing, cx);
        let heart = self.heart(Some(index), cx);
        let s = &self.songs[index];
        let title = self.prefs.title(s).to_owned();
        let artist = self.prefs.artist(s).to_owned();
        // One that is about to show would cover the menu of the row.
        let tooltips = self.popup.is_none();
        let d = button(("song", at), cx, move |s, _, cx| s.play(at, cx))
            .aria_label(format!("{title} by {artist}"))
            .aria_selected(selected)
            .h(r(ROW))
            .w_full()
            .gap(r(12.))
            .px(r(8.))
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
                    .child(
                        div()
                            .id(("title", index))
                            .when(tooltips, |d| d.tooltip(hint(title.clone())))
                            .truncate()
                            .title()
                            .when(current, |d| d.text_color(t.bright))
                            .child(title),
                    )
                    .child(
                        div()
                            .id(("artist", index))
                            .when(tooltips, |d| d.tooltip(hint(artist.clone())))
                            .truncate()
                            .small()
                            .text_color(t.dim)
                            .child(artist),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .small()
                    .text_color(t.dim)
                    .child(duration(s.duration)),
            );
        animate(d, current, move |d, f| {
            let rest = t
                .hover
                .opacity(f.hover.max(if selected { 0.7 } else { 0. }));
            // Hearts stay out of the way until the row is pointed at or marked.
            let shown = if favorite { 1. } else { f.hover };
            d.bg(mix(
                rest,
                t.accent.opacity(0.13 + 0.05 * f.hover),
                f.selected,
            ))
            .child(div().opacity(shown).child(heart))
        })
    }

    fn search_field(&self, w: &Window, cx: &Cx) -> Div {
        let t = theme(cx);
        let focused = self.search.focus_handle(cx).is_focused(w);
        let empty = self.query.search.is_empty();
        row()
            .flex_shrink_0()
            .gap(r(6.))
            .child(
                located(row().id("search-field"))
                    .tooltip(hint(SEARCH_HINT))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(r(38.))
                    .rounded(r(10.))
                    .bg(t.field)
                    .border_1()
                    .border_color(if focused {
                        t.accent
                    } else {
                        transparent_black()
                    })
                    .pl(r(11.))
                    .pr(r(5.))
                    .gap(r(9.))
                    .text_color(t.faint)
                    .child(glyph("Search", 16.))
                    .child(self.search.clone())
                    .when(!empty, |d| {
                        d.child(
                            icon("clear-search", "X", 14., "Clear search", cx, |s, w, cx| {
                                s.search.update(cx, |input, cx| input.reset(w, cx))
                            })
                            .size(r(26.)),
                        )
                    }),
            )
            .child(if self.loading {
                row()
                    .size(r(32.))
                    .justify_center()
                    .child(spinner("RefreshCw", 16., t.faint))
                    .into_any_element()
            } else {
                icon(
                    "refresh",
                    "RefreshCw",
                    16.,
                    "Refresh song list",
                    cx,
                    |s, _, cx| s.reload(cx),
                )
                .into_any_element()
            })
    }

    /// A pill that opens a menu.
    fn trigger(
        &self,
        menu: Popup,
        id: &'static str,
        label: String,
        active: bool,
        cx: &Cx,
    ) -> Control {
        let open = self.popup == Some(menu);
        let d = self
            .popup_button(id, menu, cx)
            .aria_expanded(open)
            .min_w_0()
            .flex_shrink(1.)
            .child(div().min_w_0().truncate().child(label))
            .child(chevron(12., f32::from(open)));
        pill(d, active, cx)
    }

    fn filters(&self, cx: &Cx) -> Div {
        let q = &self.query;
        let p = &self.prefs;
        let favorites = q.favorites.is_some();
        let tags = match q.tags.as_slice() {
            [] => "Tags".to_owned(),
            [tag] => tag.clone(),
            tags => format!("{} tags", tags.len()),
        };
        let collection = if q.collection.is_empty() {
            "Collections".to_owned()
        } else {
            q.collection.clone()
        };
        let only = button("only-favorites", cx, move |s, _, cx| {
            s.query.favorites = (!favorites).then(Default::default);
            s.requery(false, cx);
        })
        .aria_label("Show only favorites")
        .aria_toggled(favorites.into())
        .tooltip(hint(if favorites {
            "Show all songs"
        } else {
            "Show only favorites"
        }))
        .child(glyph(if favorites { "HeartFilled" } else { "Heart" }, 14.));
        let (symbol, direction) = if p.descending {
            ("ArrowDownWideNarrow", "Sort ascending")
        } else {
            ("ArrowUpWideNarrow", "Sort descending")
        };
        row()
            .flex_shrink_0()
            .gap(r(6.))
            .child(pill(only, favorites, cx))
            .child(self.trigger(Popup::Tags, "tags", tags, !q.tags.is_empty(), cx))
            .child(self.trigger(
                Popup::Collections,
                "collection",
                collection,
                !q.collection.is_empty(),
                cx,
            ))
            .child(div().flex_1())
            .child(self.trigger(
                Popup::Sort,
                "sort",
                label_of(Sort::ALL, p.sort).to_owned(),
                false,
                cx,
            ))
            .child(
                icon("direction", symbol, 16., direction, cx, |s, _, cx| {
                    s.prefs.descending = !s.prefs.descending;
                    s.requery(false, cx);
                    s.changed(cx);
                })
                .size(r(30.)),
            )
    }

    fn filtered(&self) -> bool {
        let q = &self.query;
        !(q.search.is_empty()
            && q.tags.is_empty()
            && q.collection.is_empty()
            && q.favorites.is_none())
    }

    /// How much of the library is showing. Hidden while that is all of it.
    fn status(&self, cx: &Cx) -> Option<Div> {
        let t = theme(cx);
        let text = if self.loading {
            format!(
                "Loading, {} songs so far",
                count(self.progress.load(Ordering::Relaxed))
            )
        } else if self.filtered() {
            format!(
                "{} of {} songs",
                count(self.order.len()),
                count(self.songs.len())
            )
        } else {
            return None;
        };
        Some(
            row()
                .flex_shrink_0()
                .h(r(28.))
                .pl(r(8.))
                .justify_between()
                .small()
                .text_color(t.dim)
                .child(text)
                .when(self.filtered(), |d| {
                    d.child(text_button("Clear filters", cx, |s, w, cx| {
                        s.clear_filters(w, cx)
                    }))
                }),
        )
    }

    pub(super) fn clear_filters(&mut self, w: &Window, cx: &mut Cx) {
        self.search.update(cx, |input, cx| input.reset(w, cx));
        self.query = Query {
            tag_all: true,
            ..Default::default()
        };
        self.requery(false, cx);
    }

    fn songs(&self, cx: &Cx) -> AnyElement {
        let t = theme(cx);
        // Loading, empty and error messages share one centered layout.
        let message = |symbol: AnyElement, title: &'static str, text: String| {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(r(6.))
                .px(r(24.))
                .text_center()
                .text_color(t.dim)
                .child(row().mb(r(6.)).text_color(t.faint).child(symbol))
                .child(div().title().text_color(t.text).child(title))
                .child(text)
        };
        let symbol = |name| glyph(name, 32.).into_any_element();
        if let Some(error) = &self.load_error {
            return message(symbol("FolderOpen"), "Find your music", error.clone())
                .child(
                    row()
                        .mt(r(12.))
                        .gap(r(8.))
                        .child(primary(
                            action("Choose osu! folder", "", cx, |s, _, cx| s.choose_folder(cx)),
                            cx,
                        ))
                        .child(action("Try again", "", cx, |s, _, cx| s.reload(cx))),
                )
                .into_any_element();
        }
        if self.order.is_empty() {
            return if self.loading {
                message(
                    spinner("LoaderCircle", 32., t.faint).into_any_element(),
                    "Loading your music",
                    "This is quicker next time.".into(),
                )
            } else if self.filtered() {
                message(
                    symbol("SearchX"),
                    "No songs found",
                    "Try another search or fewer filters.".into(),
                )
            } else {
                message(
                    symbol("Music2"),
                    "No songs yet",
                    "Download maps in osu!lazer, then refresh the list.".into(),
                )
            }
            .into_any_element();
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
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
            .child(
                self.scrollbar(ScrollTarget::Library, cx)
                    .right(r(4. - self.gutter())),
            )
            .into_any_element()
    }

    pub(super) fn list(&self, w: &Window, cx: &Cx) -> Div {
        let t = theme(cx);
        col()
            .bg(t.panel)
            .px(r(self.gutter()))
            .pt(r(12.))
            .when(self.fullscreen, |d| d.pb(r(self.transport_inset())))
            .child(self.search_field(w, cx))
            .child(self.filters(cx).py(r(8.)))
            .children(self.status(cx))
            .child(
                col()
                    .relative()
                    .flex_1()
                    .child(read_bounds(self.maps.area.clone()))
                    .child(col().flex_1().min_h(r(maps::SONGS)).child(self.songs(cx)))
                    .children(self.maps_panel(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Thumbs;
    use core::prelude::v1::test;

    #[test]
    fn artwork_in_view_outlives_what_scrolled_past() {
        const VISIBLE: usize = 200;
        const KEPT: usize = VISIBLE + Thumbs::SPARE;
        let mut thumbs = Thumbs::default();
        thumbs.finish("current".into(), None, VISIBLE);
        for i in 0..KEPT * 2 {
            assert!(thumbs.get("current").is_some());
            thumbs.finish(i.to_string(), None, VISIBLE);
        }
        assert_eq!(thumbs.loaded.len(), KEPT);
        assert!(thumbs.get("0").is_none());
    }

    #[test]
    fn decodes_are_bounded_and_never_repeated_at_once() {
        let mut thumbs = Thumbs::default();
        assert!(thumbs.begin("a") && !thumbs.begin("a"));
        for hash in ["b", "c", "d"] {
            assert!(thumbs.begin(hash));
        }
        assert!(!thumbs.begin("e"));
        thumbs.finish("a".into(), None, 10);
        assert!(thumbs.begin("e"));
    }
}
