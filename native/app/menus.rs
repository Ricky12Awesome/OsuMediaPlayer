//! Menus and dialogs: one floating surface, one kind of row, and where they go.
use super::*;
mod dialogs;
mod facets;
mod song;
pub(super) use facets::Facets;
pub(super) use song::Submenu;

/// The height of a menu row.
const ROW: f32 = 32.;
/// The height of a line between groups of rows, with its margins.
const SEPARATOR: f32 = 11.;
/// The height a surface adds around its rows: padding and border on both sides.
const FRAME: f32 = 14.;
const RADIUS: f32 = 12.;
/// The space kept clear between a surface and the edges of the window.
const MARGIN: f32 = 12.;
/// The space between a menu and what opened it.
const GAP: f32 = 6.;
/// A cursor that rests on no row, as when the pointer opened the menu.
const NOWHERE: usize = usize::MAX;

/// The closest place to `start` that keeps a length inside the window.
fn fit(start: f32, length: f32, window: f32) -> f32 {
    start.clamp(MARGIN, (window - length - MARGIN).max(MARGIN))
}

/// What every menu, popover and dialog is drawn on. Use `scrolling` for what may not fit.
fn surface(id: &'static str, radius: f32, cx: &Cx) -> Stateful<Div> {
    located(col().id(id))
        .occlude()
        .p(r(6.))
        .raised(radius, cx)
        .shadow(floating())
        // The layer behind closes the popup when it is pressed.
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
}

/// The rows of a surface, which stays in place while they scroll.
fn scrolling() -> Stateful<Div> {
    col().id("rows").overflow_y_scroll()
}

fn separator(cx: &Cx) -> Div {
    div()
        .flex_shrink_0()
        .my(r(5.))
        .mx(r(10.))
        .h(r(1.))
        .bg(theme(cx).border)
}

/// A row of a menu. Children follow the label, so a count or an icon ends up on the right.
pub(super) fn option(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let t = theme(cx);
    let d = button(id, cx, action)
        .w_full()
        .justify_start()
        .gap(r(8.))
        .h(r(ROW))
        .px(r(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .aria_selected(active)
        .child(div().flex_1().min_w_0().truncate().child(label.into()));
    animate(d, active, move |d, f| {
        d.text_color(mix(t.text, t.bright, f.selected)).bg(mix(
            t.hover.opacity(f.hover),
            t.accent.opacity(0.13 + 0.06 * f.hover),
            f.selected,
        ))
    })
}
/// Marks the row that is in effect.
pub(super) fn check(d: Control, active: bool, cx: &Cx) -> Control {
    d.when(active, |d| {
        d.child(
            row()
                .text_color(theme(cx).accent)
                .child(glyph("Check", 14.)),
        )
    })
}

/// What a menu shows instead of rows.
fn nothing(symbol: &str, title: impl Into<SharedString>, text: &'static str, cx: &Cx) -> Div {
    let t = theme(cx);
    col()
        .flex_shrink_0()
        .items_center()
        .text_center()
        .gap(r(4.))
        .px(r(16.))
        .py(r(20.))
        .child(
            row()
                .mb(r(4.))
                .text_color(t.faint)
                .child(glyph(symbol, 24.)),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(div().small().text_color(t.dim).child(text))
}

impl Music {
    // The trigger owns the anchor while its popup is open. Option clicks and
    // pointer movements inside the popup must never relocate it.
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
        self.cursor = match menu {
            Popup::Picker(_) => self.panel.picker.as_ref().map_or(0, |p| p.selected),
            Popup::Sort => Sort::ALL
                .iter()
                .position(|(sort, _)| *sort == self.prefs.sort)
                .unwrap_or_default(),
            _ => 0,
        };
        match menu {
            Popup::Tags | Popup::Collections => self.open_facets(menu == Popup::Tags, w, cx),
            Popup::Shortcuts => self.shortcuts_scroll.set_offset(Point::default()),
            Popup::Color(i) => self.start_color(i),
            _ => {}
        }
        cx.notify();
    }

    /// Picking the current field again turns its direction around.
    fn sort(&mut self, at: usize, cx: &mut Cx) {
        let sort = Sort::ALL[at].0;
        self.prefs.descending = if sort == self.prefs.sort {
            !self.prefs.descending
        } else {
            sort.starts_descending()
        };
        self.prefs.sort = sort;
        self.popup = None;
        self.requery(false, cx);
        self.changed(cx);
    }

    pub(super) fn popup_key(&mut self, key: &str, w: &mut Window, cx: &mut Cx) -> bool {
        let facets = matches!(self.popup, Some(Popup::Tags | Popup::Collections));
        let rows = match self.popup {
            Some(Popup::Sort) => Sort::ALL.len(),
            Some(Popup::Picker(_)) => self.panel.picker.as_ref().map_or(0, |p| p.labels.len()),
            // The first position is above the list, on what clears the filter.
            Some(Popup::Tags | Popup::Collections) => self.facets.rows.len() + 1,
            Some(Popup::Song(index)) => self.song_rows(index),
            _ => return false,
        };
        let Some(last) = rows.checked_sub(1) else {
            return false;
        };
        match key {
            "down" => self.cursor = self.cursor.wrapping_add(1).min(last),
            "up" => self.cursor = self.cursor.saturating_sub(1).min(last),
            "pagedown" if facets => self.cursor = (self.cursor + self.facets_page()).min(last),
            "pageup" if facets => self.cursor = self.cursor.saturating_sub(self.facets_page()),
            // These edit the search text of a tag or collection menu.
            "home" if !facets => self.cursor = 0,
            "end" if !facets => self.cursor = last,
            "space" if facets => return false,
            "enter" | "space" => match self.popup {
                Some(Popup::Sort) => self.sort(self.cursor, cx),
                Some(Popup::Picker(_)) => self.pick(self.cursor, cx),
                Some(Popup::Song(index)) => self.pick_song_row(index, cx),
                _ => self.pick_facet(w, cx),
            },
            "left" | "right" if matches!(self.popup, Some(Popup::Song(_))) => {
                self.step_submenu(key == "right")
            }
            _ => return false,
        }
        if facets {
            self.facets
                .scroll
                .scroll_to_item(self.cursor.saturating_sub(1), ScrollStrategy::Nearest);
        }
        cx.notify();
        true
    }

    /// The space above and below the button that opened the popup.
    fn beside_trigger(&self) -> (f32, f32) {
        let trigger = self.anchor.get();
        let above = f32::from(trigger.top()) / self.zoom;
        let below = self.height() - f32::from(trigger.bottom()) / self.zoom;
        (above - GAP - MARGIN, below - GAP - MARGIN)
    }

    /// A surface under its trigger, or above it if only that side has the space.
    /// One that fits on neither side slides over the trigger.
    fn dropdown(&self, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let trigger = self.anchor.get();
        let (left, right) = (
            f32::from(trigger.left()) / self.zoom,
            f32::from(trigger.right()) / self.zoom,
        );
        let width = width.min(self.width() - 2. * MARGIN);
        // Without space to the right, line up with the trigger's other edge.
        let x = if left + width + MARGIN <= self.width() {
            left
        } else {
            right - width
        };
        let (above, below) = self.beside_trigger();
        let up = below < height && above > below;
        let inset = self.height() - if up { above } else { below } - MARGIN;
        let y = r(fit(inset, height, self.height()));
        surface("popup", RADIUS, cx)
            .absolute()
            .left(r(fit(x, width, self.width())))
            .map(|d| if up { d.bottom(y) } else { d.top(y) })
            .w(r(width))
            .max_h(r(self.height() - 2. * MARGIN))
    }

    fn sort_menu(&self, cx: &Cx) -> Stateful<Div> {
        let t = theme(cx);
        let (symbol, direction) = if self.prefs.descending {
            ("ArrowDownWideNarrow", "descending")
        } else {
            ("ArrowUpWideNarrow", "ascending")
        };
        let rows = Sort::ALL.iter().enumerate().map(|(i, (sort, label))| {
            let active = self.prefs.sort == *sort;
            let d = option(("sort", i), *label, active, cx, move |s, _, cx| {
                s.sort(i, cx)
            })
            .when(active, |d| {
                d.aria_label(format!("{label}, {direction}"))
                    .child(row().text_color(t.accent).child(glyph(symbol, 15.)))
            });
            self.option_cursor(d, i, cx)
        });
        self.dropdown(180., FRAME + ROW * Sort::ALL.len() as f32, cx)
            .child(scrolling().children(rows))
    }

    fn queue_menu(&self, cx: &Cx) -> Stateful<Div> {
        const QUEUED: f32 = 52.;
        let pending = &self.queue.pending;
        let bottom = self.transport_height() + 8.;
        let menu = surface("popup", RADIUS, cx)
            .absolute()
            .right(r(MARGIN))
            .bottom(r(bottom))
            .w(r(340_f32.min(self.width() - 2. * MARGIN)))
            .max_h(r(self.height() - bottom - MARGIN));
        if pending.is_empty() {
            return menu.child(nothing(
                "ListMusic",
                "Nothing up next",
                "Right-click a song to add it to the queue.",
                cx,
            ));
        }
        menu.child(
            row()
                .flex_shrink_0()
                .justify_between()
                .h(r(36.))
                .pl(r(8.))
                .pr(r(4.))
                .mb(r(2.))
                .child(div().title().child("Up next"))
                .child(text_button("Clear", cx, |s, _, _| s.queue.pending.clear())),
        )
        .child(
            uniform_list(
                "pending",
                pending.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| s.queued_row(i, QUEUED, cx)).collect()
                }),
            )
            .min_h(r(QUEUED))
            .h(r(QUEUED * pending.len().min(7) as f32)),
        )
    }

    fn queued_row(&mut self, at: usize, height: f32, cx: &mut Cx) -> Control {
        let t = theme(cx);
        let index = self.queue.pending[at];
        let art = self.thumb(Some(index), 36., false, cx);
        let song = &self.songs[index];
        let title = self.prefs.title(song).to_owned();
        let artist = self.prefs.artist(song).to_owned();
        let remove = icon(
            ("remove", at),
            "X",
            15.,
            format!("Remove {title} from the queue"),
            cx,
            move |s, _, _| {
                s.queue.pending.remove(at);
            },
        )
        .size(r(36.));
        let d = row()
            .id(("queued", at))
            .w_full()
            .h(r(height))
            .pl(r(8.))
            .pr(r(4.))
            .gap(r(10.))
            .rounded(r(8.))
            .child(art)
            .child(
                col()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().truncate().small().text_color(t.dim).child(artist)),
            );
        animate(d, false, move |d, f| {
            d.bg(t.hover.opacity(f.hover))
                // Touch has no hover, so the button never disappears entirely.
                .child(div().opacity(0.5 + 0.5 * f.hover).child(remove))
        })
    }

    pub(super) fn overlay(&self, kind: Popup, cx: &Cx) -> Div {
        let trigger_width = f32::from(self.anchor.get().size.width) / self.zoom;
        let layer = row()
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .justify_center()
            .on_any_mouse_down(cx.listener(|this, _, w, cx| {
                if this.panel.color.is_some() {
                    this.finish_color(true, cx);
                } else {
                    this.popup = None;
                }
                w.focus(&this.focus, cx);
                cx.stop_propagation();
                cx.notify();
            }));
        let menu = match kind {
            Popup::Song(index) => return layer.children(self.song_menu(index, cx)),
            Popup::Tags | Popup::Collections => self.facet_menu(kind == Popup::Tags, cx),
            Popup::Sort => self.sort_menu(cx),
            Popup::Queue => self.queue_menu(cx),
            Popup::Picker(_) => {
                let rows = self.panel.picker.as_ref().map_or(0, |p| p.labels.len());
                self.dropdown(
                    trigger_width.clamp(150., 230.),
                    FRAME + ROW * rows as f32,
                    cx,
                )
                .child(scrolling().child(self.picker_menu(cx).flex_shrink_0()))
            }
            Popup::Color(index) => self
                .dropdown(272., 258., cx)
                .child(scrolling().child(self.color_menu(index, cx).flex_shrink_0())),
            Popup::Shortcuts => return dim(layer).child(self.shortcuts(cx)),
            Popup::Reset | Popup::Cache => {
                return dim(layer).child(self.confirm(kind == Popup::Reset, cx));
            }
        };
        layer.child(menu)
    }
}

/// Dialogs ask for an answer, so the player steps back behind them.
fn dim(layer: Div) -> Div {
    layer.bg(black().opacity(0.6))
}
