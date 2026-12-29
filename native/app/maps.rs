//! The maps of the selected song, in a panel split off the bottom of the song list.
use super::*;

const ROW: f32 = 36.;
const HEADER: f32 = 42.;
/// What the songs above keep, however tall the panel is meant to be.
pub(super) const SONGS: f32 = 1.5 * list::ROW;

#[derive(Default)]
pub(super) struct Maps {
    /// The song and the search that the panel was last filled for.
    song: Option<Arc<Song>>,
    search: String,
    index: usize,
    /// The positions of the listed maps among those of the song.
    pub listed: Vec<usize>,
    pub scroll: UniformListScrollHandle,
    /// What the songs and this panel divide between them.
    pub area: Rc<Cell<Bounds<Pixels>>>,
}

impl Music {
    /// Fills the panel for the selected song, or for the current one while a filter hides it.
    pub(super) fn update_maps(&mut self) {
        let selected = self.selected.and_then(|at| self.order.get(at).copied());
        let index = selected.or(self.current);
        let song = index.and_then(|index| self.songs.get(index));
        if self.maps.song.as_ref().map(Arc::as_ptr) == song.map(Arc::as_ptr)
            && self.maps.search == self.query.search
        {
            return;
        }
        let song = song.cloned();
        let listed = song
            .as_ref()
            .map_or_else(Vec::new, |song| query::maps(song, &self.query.search));
        let shown = song.as_ref().map(|song| self.shown_map(song));
        let at = listed.iter().position(|&map| Some(map) == shown);
        let maps = &mut self.maps;
        maps.scroll
            .scroll_to_item_strict(at.unwrap_or(0), ScrollStrategy::Center);
        maps.song = song;
        maps.search.clone_from(&self.query.search);
        maps.index = index.unwrap_or(0);
        maps.listed = listed;
    }

    /// The picked map of a song, or else the first one that looks like the song.
    fn shown_map(&self, song: &Song) -> usize {
        let at = if let Some(picked) = self.prefs.picked(song) {
            song.maps.iter().position(|map| map.hash == picked.hash)
        } else {
            song.maps
                .iter()
                .position(|map| map.background.is_none() && map.video.is_none())
        };
        at.unwrap_or(0)
    }

    /// Remembers a map for its song and plays the song with it. All maps of a song share
    /// its audio, so one that is playing goes on without a break.
    fn pick_map(&mut self, index: usize, map: usize, cx: &mut Cx) {
        let Some(song) = self.songs.get(index).cloned() else {
            return;
        };
        let Some(map) = song.maps.get(map) else {
            return;
        };
        self.change_media(cx, |s| {
            let picked = &mut s.prefs.picked_maps;
            picked.insert(song.id.clone(), map.hash.clone());
        });
        if self.current == Some(index) {
            if !self.playing {
                self.toggle(cx);
            }
            self.sync_services();
        } else if let Some(at) = self.order.iter().position(|&other| other == index) {
            self.play(at, cx);
        }
        self.changed(cx);
    }

    fn map_row(&self, song: &Song, at: usize, cx: &Cx) -> Control {
        let t = theme(cx);
        let index = self.maps.index;
        let position = self.maps.listed[at];
        let map = &song.maps[position];
        let shown = self.shown_map(song) == position;
        let current = shown && self.current == Some(index);
        let stars = format!("{:.2}", map.stars);
        let d = button(("map", at), cx, move |s, _, cx| {
            s.pick_map(index, position, cx)
        })
        .aria_label(format!("{}, {stars} stars", map.name))
        .aria_selected(shown)
        .h(r(ROW))
        .w_full()
        .gap(r(12.))
        .px(r(8.))
        .child(
            div()
                .id(("map-name", at))
                .tooltip(hint(map.name.clone()))
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .when(current, |d| d.text_color(t.bright))
                .child(map.name.clone()),
        )
        .child(
            row()
                .flex_shrink_0()
                .gap(r(4.))
                .small()
                .text_color(t.dim)
                .child(glyph("StarFilled", 11.))
                .child(stars),
        );
        animate(d, current, move |d, f| {
            let rest = t.hover.opacity(f.hover.max(if shown { 0.7 } else { 0. }));
            d.bg(mix(
                rest,
                t.accent.opacity(0.13 + 0.05 * f.hover),
                f.selected,
            ))
        })
    }

    fn maps_header(&self, song: &Song, cx: &Cx) -> Control {
        let t = theme(cx);
        let hidden = self.prefs.maps_hidden;
        let (listed, all) = (self.maps.listed.len(), song.maps.len());
        let total = if listed == all {
            count(all)
        } else {
            format!("{} of {}", count(listed), count(all))
        };
        let label = if hidden { "Show maps" } else { "Hide maps" };
        let d = button("maps-header", cx, |s, _, cx| {
            s.set(cx, |p| p.maps_hidden = !p.maps_hidden)
        })
        .aria_label(label)
        .aria_expanded(!hidden)
        .tooltip(hint(label))
        .w_full()
        .h(r(30.))
        .my(r(6.))
        .px(r(8.))
        .gap(r(8.))
        .child(div().font_weight(FontWeight::BOLD).child("Maps"))
        .child(div().flex_1().small().text_color(t.dim).child(total))
        .child(chevron(14., 1. - self.motion.maps.fraction));
        animate(d, false, move |d, f| {
            d.text_color(mix(t.dim, t.text, f.hover))
                .bg(t.hover.opacity(f.hover))
        })
    }

    fn maps_divider(&self, cx: &Cx) -> Control {
        let t = theme(cx);
        let area = self.maps.area.clone();
        let edge = |d: Div| d.absolute().top_0().left_0().right_0();
        let d = located(edge(div()).id("maps-divider"))
            .h(r(6.))
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.drag = Some(Drag::Maps(area.get()));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        animate(d, false, move |d, f| {
            d.child(
                edge(div())
                    .h(r(2.))
                    .bg(t.accent.opacity(f.hover.max(f.press))),
            )
        })
    }

    /// Only the header is left of a hidden panel. It shrinks before the songs above it do.
    pub(super) fn maps_panel(&self, cx: &Cx) -> Option<Div> {
        let song = self.maps.song.as_ref().filter(|_| self.prefs.maps)?;
        let open = self.motion.maps.fraction;
        let gutter = self.gutter();
        Some(
            col()
                .relative()
                .h(r(HEADER + (self.prefs.maps_height - HEADER) * open))
                .min_h(r(HEADER))
                .mx(r(-gutter))
                .px(r(gutter))
                .border_t_1()
                .border_color(theme(cx).border)
                .overflow_hidden()
                .child(self.maps_header(song, cx))
                .when(open > 0., |d| {
                    let song = song.clone();
                    let rows = uniform_list(
                        "maps",
                        self.maps.listed.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|at| this.map_row(&song, at, cx)).collect()
                        }),
                    );
                    d.child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(rows.track_scroll(&self.maps.scroll).size_full())
                            .child(self.scrollbar(ScrollTarget::Maps, cx).right(r(4. - gutter))),
                    )
                    .child(self.maps_divider(cx))
                }),
        )
    }
}
