//! The searchable tag and collection menus.
use super::*;

const WIDTH: f32 = 280.;
const SEARCH: f32 = 34.;
const TOOLBAR: f32 = 44.;
const EMPTY: f32 = 128.;
/// The rows in view before the list scrolls.
const VISIBLE: usize = 8;

pub(in crate::app) struct Facets {
    pub input: Entity<TextInput>,
    text: String,
    /// The matching rows, as positions in the full list.
    pub(super) rows: Vec<usize>,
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

impl Music {
    pub(super) fn open_facets(&mut self, tags: bool, w: &mut Window, cx: &mut Cx) {
        self.facets.input.update(cx, |input, cx| {
            input.reset(w, cx);
            input.placeholder = if tags {
                "Search tags"
            } else {
                "Search collections"
            }
            .into();
            input.focus(w, cx);
        });
        self.filter_facets(cx);
        let rows = if tags { &self.tags } else { &self.collections };
        if let Some(at) = rows.iter().position(|(name, _)| self.has_facet(tags, name)) {
            self.cursor = at + 1;
            self.facets
                .scroll
                .scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    fn has_facet(&self, tags: bool, name: &str) -> bool {
        if tags {
            self.query.tags.iter().any(|tag| tag == name)
        } else {
            self.query.collection == name
        }
    }

    pub(in crate::app) fn filter_facets(&mut self, cx: &Cx) {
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
        // Enter picks the best match of a search instead of clearing the filter.
        self.cursor = usize::from(!terms.is_empty());
        self.facets.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// How many rows a page key moves by.
    pub(super) fn facets_page(&self) -> usize {
        let list = self.facets.scroll.0.borrow().base_handle.bounds();
        (f32::from(list.size.height) / self.zoom / ROW)
            .round()
            .max(1.) as usize
    }

    pub(super) fn pick_facet(&mut self, w: &mut Window, cx: &mut Cx) {
        match self.cursor.checked_sub(1) {
            None => self.select_facet(None, w, cx),
            Some(at) => {
                if let Some(&at) = self.facets.rows.get(at) {
                    self.select_facet(Some(at), w, cx);
                }
            }
        }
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

    pub(super) fn facet_menu(&self, tags: bool, cx: &Cx) -> Stateful<Div> {
        let rows = match self.facets.rows.len() {
            0 => EMPTY,
            n => ROW * n.min(VISIBLE) as f32,
        };
        // The list gives way first, so the menu fits beside its trigger.
        let (above, below) = self.beside_trigger();
        let height = (FRAME + SEARCH + TOOLBAR + rows).min(above.max(below));
        self.dropdown(WIDTH, height, cx)
            .max_h(r(height))
            .child(self.facet_search(cx))
            .child(if tags {
                self.tag_toolbar(cx)
            } else {
                let all = self.query.collection.is_empty();
                let d = option(
                    "all-facets",
                    "All collections",
                    all,
                    theme(cx),
                    cx,
                    |s, w, cx| s.select_facet(None, w, cx),
                );
                row()
                    .flex_shrink_0()
                    .h(r(TOOLBAR))
                    .child(self.option_cursor(check(d, all, cx), 0, cx))
            })
            .child(self.facet_list(tags, cx))
    }

    fn facet_search(&self, cx: &Cx) -> Div {
        let t = theme(cx);
        row()
            .flex_shrink_0()
            .h(r(SEARCH))
            .pl(r(10.))
            .pr(r(4.))
            .gap(r(8.))
            .rounded(r(8.))
            .bg(t.field)
            .text_color(t.faint)
            .child(glyph("Search", 15.))
            .child(self.facets.input.clone())
            .when(!self.facets.text.is_empty(), |d| {
                d.child(
                    icon("clear-facet", "X", 14., "Clear search", cx, |s, w, cx| {
                        s.facets.input.update(cx, |input, cx| {
                            input.reset(w, cx);
                            input.focus(w, cx);
                        })
                    })
                    .size(r(26.)),
                )
            })
    }

    fn tag_toolbar(&self, cx: &Cx) -> Div {
        let clear = button("all-facets", cx, |s, w, cx| s.select_facet(None, w, cx))
            .aria_label("Clear selected tags")
            .child("Clear");
        row()
            .flex_shrink_0()
            .h(r(TOOLBAR))
            .pl(r(10.))
            .gap(r(8.))
            .text_color(theme(cx).dim)
            .child(div().min_w_0().truncate().child("Match"))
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
            ))
            .child(div().flex_1())
            .child(self.option_cursor(
                pill(clear, false, cx).disabled(self.query.tags.is_empty()),
                0,
                cx,
            ))
    }

    fn facet_list(&self, tags: bool, cx: &Cx) -> Div {
        let count_rows = self.facets.rows.len();
        if count_rows == 0 {
            let (symbol, title, text) = match (self.facets.text.is_empty(), tags) {
                (false, _) => ("SearchX", "Nothing found", "Try another search."),
                (true, true) => ("Tag", "No tags yet", "They come from your songs."),
                (true, false) => (
                    "FolderHeart",
                    "No collections yet",
                    "Make one in osu!lazer.",
                ),
            };
            return nothing(symbol, title, text, cx)
                .flex_shrink(1.)
                .justify_center()
                .overflow_hidden();
        }
        let t = theme(cx);
        let rows =
            move |s: &mut Self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Cx| {
                let rows = if tags { &s.tags } else { &s.collections };
                range
                    .map(|at| {
                        let i = s.facets.rows[at];
                        let (name, songs) = &rows[i];
                        let active = s.has_facet(tags, name);
                        let d = option(("facet", i), name, active, t, cx, move |s, w, cx| {
                            s.select_facet(Some(i), w, cx)
                        })
                        .tooltip(hint(name));
                        s.option_cursor(check(d, active, cx), at + 1, cx).child(
                            div()
                                .flex_shrink_0()
                                .small()
                                .text_color(t.faint)
                                .child(count(*songs)),
                        )
                    })
                    .collect::<Vec<_>>()
            };
        col()
            .relative()
            .child(
                uniform_list("facet-options", count_rows, cx.processor(rows))
                    .track_scroll(&self.facets.scroll)
                    .min_h(r(ROW))
                    .h(r(ROW * count_rows.min(VISIBLE) as f32)),
            )
            .child(self.scrollbar(ScrollTarget::Facets, cx).right(r(-5.)))
    }
}
