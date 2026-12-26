use super::*;

pub(super) const MONO: &str = if cfg!(target_os = "windows") {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};
pub(super) fn fade(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(|t| 1. - (1. - t) * (1. - t))
}
pub(super) fn r(n: f32) -> Rems {
    rems(n / 16.)
}
pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
#[derive(IntoElement)]
struct Glyph {
    name: SharedString,
    n: f32,
    transform: Transformation,
}
impl RenderOnce for Glyph {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.name)
            .size(r(self.n))
            .flex_shrink_0()
            .text_color(w.text_style().color)
            .with_transformation(self.transform)
    }
}
pub(super) fn glyph(name: &str, n: f32) -> impl IntoElement {
    Glyph {
        name: format!("{name}.svg").into(),
        n,
        transform: Transformation::default(),
    }
}
pub(super) fn gradient(angle: f32, a: Hsla, b: Hsla) -> Background {
    linear_gradient(angle, linear_color_stop(a, 0.), linear_color_stop(b, 1.))
}
pub(super) fn duration(seconds: f64) -> String {
    let sec = seconds.round().max(0.) as u64;
    format!("{}:{:02}", sec / 60, sec % 60)
}
pub(super) fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(ch);
    }
    text
}

struct Hint(SharedString);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(r(360.))
            .px(r(8.))
            .py(r(5.))
            .rounded(r(4.))
            .border_1()
            .border_color(rgb(0x584b60))
            .bg(rgb(0x251f2c))
            .text_color(white())
            .text_size(r(14.))
            .line_height(r(19.))
            .shadow_md()
            .child(self.0.clone())
    }
}
pub(super) fn hint(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}

// Tests find a control by its id, so moving it can't send their clicks elsewhere.
pub(super) fn located(d: Stateful<Div>) -> Stateful<Div> {
    #[cfg(test)]
    let d = {
        let id = Element::id(&d).expect("a located control has an id");
        d.child(tests::locate(id))
    };
    d
}

pub(super) fn button(
    id: impl Into<ElementId>,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    located(row().id(id))
        .role(Role::Button)
        .justify_center()
        .cursor_pointer()
        .flex_shrink_0()
        .rounded(r(6.))
        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
            cx.stop_propagation();
            this.activity = Instant::now();
            w.focus(&this.focus, cx);
            action(this, w, cx);
            cx.notify();
        }))
}
pub(super) fn icon(
    id: impl Into<ElementId>,
    name: &str,
    n: f32,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let label = match name {
        "SkipBack" => "Previous song",
        "SkipForward" => "Next song",
        "ListMusic" => "Up next",
        "Keyboard" => "Keyboard shortcuts",
        "PanelLeftOpen" | "PanelRightOpen" => "Show song list",
        "PanelLeftClose" | "PanelRightClose" => "Hide song list",
        "VolumeX" => "Unmute",
        "Volume1" | "Volume2" => "Mute",
        "Minimize2" => "Exit fullscreen (Esc)",
        "Maximize2" => "Fullscreen view (F11)",
        "Heart" => "Add to favorites",
        "HeartFilled" => "Remove from favorites",
        "RefreshCw" => "Refresh song list",
        "ArrowDownWideNarrow" => "Sort ascending",
        "ArrowUpWideNarrow" => "Sort descending",
        "X" => "Close",
        _ => name,
    };
    labelled_icon(id, name, label, n, cx, action)
}
// The tooltip and the accessible name always say the same thing.
pub(super) fn labelled_icon(
    id: impl Into<ElementId>,
    name: &str,
    label: &str,
    n: f32,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let label = label.to_owned();
    let path = SharedString::from(format!("{name}.svg"));
    let d = button(id, cx, action)
        .aria_label(label.clone())
        .tooltip(hint(label))
        .size(r(31.))
        .text_color(rgb(0x9690a3));
    animate(d, false, move |mut d, f| {
        let base = d.text_style().color.unwrap_or(white());
        let scale = 1. - 0.04 * f.press;
        d.bg(white().opacity(f.hover * 9. / 255.))
            .text_color(mix(base, white(), f.hover))
            .child(Glyph {
                name: path,
                n,
                transform: Transformation::scale(size(scale, scale)),
            })
    })
}
pub(super) fn spinner(name: &str, n: f32, color: Hsla) -> impl IntoElement {
    svg()
        .size(r(n))
        .flex_shrink_0()
        .path(format!("{name}.svg"))
        .text_color(color)
        .with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(1500),
            Transformation::default(),
        ))
}

// Buttons shared by settings, dialogs, popups and the song list. `action` is the
// neutral form; `primary` and `danger` recolor it without changing its size.
pub(super) fn action(
    label: &'static str,
    symbol: &str,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = button(label, cx, f)
        .flex_1()
        .min_w_0()
        .gap(r(8.))
        .px(r(5.))
        .min_h(r(44.))
        .text_color(rgb(0xc0a8cd))
        .font_weight(FontWeight::EXTRA_BOLD)
        .rounded(r(7.))
        .border_1()
        .border_color(rgba(0xffffff10))
        .when(!symbol.is_empty(), |s| s.child(glyph(symbol, 15.)))
        .child(label);
    animate(d, false, |d, f| {
        d.bg(white().opacity((7. + 6. * f.hover) / 255.))
    })
}
pub(super) fn primary(d: Control, t: Theme) -> Control {
    d.border_0()
        .text_color(rgb(0x2c1424))
        .colors(false, move |d, f| d.bg(mix(t.accent, t.bright, f.hover)))
}
pub(super) fn danger(d: Control) -> Control {
    d.border_0()
        .text_color(rgb(0xfff4f7))
        .colors(false, |d, f| {
            d.bg(mix(rgb(0xbd3f60).into(), rgb(0xd45172).into(), f.hover))
        })
}
// Size an action to its label instead of filling the row.
pub(super) fn inline(d: Control) -> Control {
    d.flex_none().px(r(14.))
}
// Borderless text action with the same feedback as a popup option.
pub(super) fn text_button(
    label: &'static str,
    t: Theme,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = button(label, cx, f)
        .gap(r(5.))
        .px(r(8.))
        .py(r(3.))
        .text_color(rgb(0xba9fc7))
        .child(label);
    animate(d, false, move |mut d, f| {
        let base = d.text_style().color.unwrap_or(white());
        d.text_color(mix(base, t.pale, f.hover))
            .bg(t.accent.opacity((0.10 * f.hover).max(0.17 * f.press)))
    })
}

pub(super) fn tab(
    label: &'static str,
    symbol: &str,
    active: bool,
    t: Theme,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = button(label, cx, action)
        .relative()
        .rounded_none()
        .h(r(47.))
        .gap(r(7.))
        .pb(r(3.))
        .font_weight(FontWeight::BOLD)
        .text_color(if active {
            t.accent
        } else {
            rgb(0x8e809d).into()
        })
        .when(!symbol.is_empty(), |s| s.child(glyph(symbol, 15.)))
        .child(label)
        .when(active, |s| {
            s.child(
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .rounded(r(3.))
                    .bg(t.accent)
                    .shadow(vec![BoxShadow {
                        inset: false,
                        color: t.accent.opacity(0.4),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(5.),
                        spread_radius: px(0.),
                    }]),
            )
        });
    animate(d, active, move |d, f| {
        let normal = mix(rgb(0x8e809d).into(), t.pale, f.hover);
        d.text_color(mix(normal, t.accent, f.selected))
    })
}

pub(super) fn chevron(n: f32, open: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path("ChevronDown.svg")
        .size(r(n))
        .flex_shrink_0()
        .text_color(color)
        .with_transformation(Transformation::rotate(radians(open * std::f32::consts::PI)))
}

pub(super) fn read_bounds(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .inset_0()
        .size_full()
}
pub(super) fn ratio(b: Bounds<Pixels>, x: Pixels) -> f32 {
    ((x - b.left()) / b.size.width.max(px(1.))).clamp(0., 1.)
}

// The thumb center travels between two inset endpoints, just like an HTML range input.
pub(super) fn slider_ratio(b: Bounds<Pixels>, x: Pixels, diameter: f32, zoom: f32) -> f32 {
    let width = px(diameter * zoom).min(b.size.width);
    ((x - b.left() - width / 2.) / (b.size.width - width).max(px(1.))).clamp(0., 1.)
}

impl Music {
    pub(super) fn width(&self) -> f32 {
        f32::from(self.viewport.width) / self.zoom
    }
    pub(super) fn height(&self) -> f32 {
        f32::from(self.viewport.height) / self.zoom
    }
    pub(super) fn small(&self) -> bool {
        self.width() <= 760.
    }
    pub(super) fn panel_width(&self, list: bool, preferred: f32) -> f32 {
        let other = if list {
            if self.prefs.settings_open {
                self.prefs.settings_width + 7.
            } else {
                0.
            }
        } else if self.prefs.sidebar_hidden {
            0.
        } else {
            self.prefs.list_width + 7.
        };
        let (min, max) = if list { (466., 720.) } else { (416., 520.) };
        preferred.clamp(min, (self.width() - 367. - other).clamp(min, max))
    }
    fn divider(&self, list: bool, cx: &Cx) -> Control {
        let t = self.theme();
        row()
            .id(if list {
                "list-divider"
            } else {
                "tools-divider"
            })
            .w(r(7.))
            .h_full()
            .flex_shrink_0()
            .justify_center()
            .cursor(CursorStyle::ResizeLeftRight)
            .bg(t.app)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.drag = Some(if list { Drag::List } else { Drag::Settings });
                    cx.notify();
                }),
            )
            .map(|d| {
                animate(d, false, move |d, f| {
                    let hot = f.hover.max(f.press);
                    d.child(
                        div()
                            .h(r(46. + hot * 22.))
                            .w(r(3.))
                            .rounded_full()
                            .bg(mix(rgba(0xffffff1c).into(), t.accent, hot))
                            .shadow(vec![BoxShadow {
                                inset: false,
                                color: t.accent.opacity(0.32 * hot),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(7.),
                                spread_radius: px(0.),
                            }]),
                    )
                })
            })
    }

    fn side_panel(&self, list: bool, w: &Window, cx: &Cx) -> Div {
        let left = list == self.prefs.list_left;
        let (panel, motion, width) = if list {
            (self.list(w, cx), &self.motion.list, self.prefs.list_width)
        } else {
            (
                self.settings(cx),
                &self.motion.settings,
                self.prefs.settings_width,
            )
        };
        // Slide a full-size panel through a clipping viewport so text, rows and
        // scrollbars keep their geometry while the stage expands or contracts.
        let width = (self.panel_width(list, width) + 7.) * motion.fraction;
        div()
            .flex()
            .items_stretch()
            .h_full()
            .w(r(width))
            .flex_shrink_0()
            .overflow_hidden()
            .opacity(motion.opacity)
            .when(left, |d| d.justify_end())
            .when(!left, |d| d.child(self.divider(list, cx)))
            .child(panel)
            .when(left, |d| d.child(self.divider(list, cx)))
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        let k = &e.keystroke;
        let ctrl = k.modifiers.control || k.modifiers.platform;
        let key = k.key.as_str();
        if self.color_draft.is_some() && matches!(key, "escape" | "enter") {
            self.finish_color(key == "enter", cx);
            w.focus(&self.focus, cx);
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.editing.is_some() && self.editor.focus_handle(cx).is_focused(w) {
            match key {
                "escape" => self.editing = None,
                "enter" | "tab" => self.commit_edit(cx),
                _ => return,
            }
            w.focus(&self.focus, cx);
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let editing = self.search.focus_handle(cx).is_focused(w)
            || self.filter.focus_handle(cx).is_focused(w);
        if key == "escape" {
            if self.popup.take().is_some() || editing {
                w.focus(&self.focus, cx);
            } else if self.prefs.settings_open {
                self.prefs.settings_open = false;
            } else if self.fullscreen {
                w.toggle_fullscreen();
            }
        } else if self.popup.is_some() {
            self.popup_key(key, w, cx);
            return;
        } else if key == "f11" {
            w.toggle_fullscreen();
        } else if ctrl {
            match key {
                "f" | "k" => {
                    self.prefs.sidebar_hidden = false;
                    self.search.update(cx, |input, cx| input.focus(w, cx));
                }
                "s" => self.prefs.sidebar_hidden = !self.prefs.sidebar_hidden,
                "e" => {
                    self.auto_hide = !self.auto_hide;
                    self.hidden = false;
                    self.activity = Instant::now();
                }
                "=" | "+" | "-" | "0" => {
                    let levels = [
                        25u16, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400,
                        500,
                    ];
                    let at = levels
                        .iter()
                        .position(|n| *n == (self.zoom * 100.).round() as u16)
                        .unwrap_or(7);
                    let next = match key {
                        "0" => 7,
                        "-" => at.saturating_sub(1),
                        _ => (at + 1).min(levels.len() - 1),
                    };
                    self.zoom = levels[next] as f32 / 100.;
                    self.zoom_until = Some(Instant::now() + Duration::from_millis(1000));
                }
                "q" => cx.quit(),
                _ => return,
            }
        } else if key == "tab" && !k.modifiers.alt && !self.prefs.settings_open {
            w.focus(&self.focus, cx);
            self.prefs.caption = !self.prefs.caption;
        } else if matches!(key, "up" | "down" | "enter") && (editing || !self.prefs.settings_open) {
            if !self.order.is_empty() {
                let at = self.selected.unwrap_or(0);
                let at = match key {
                    "up" => at.saturating_sub(1),
                    "down" => (at + 1).min(self.order.len() - 1),
                    _ => at,
                };
                w.focus(&self.focus, cx);
                self.play(at, cx);
            }
        } else if !editing && !k.modifiers.alt && (!self.prefs.settings_open || key == "i") {
            match key {
                "i" => {
                    self.prefs.debug = !self.prefs.debug;
                    self.load_debug(cx);
                }
                "space" if !k.modifiers.shift => self.toggle(cx),
                "a" if !k.modifiers.shift => self.step(true, false, cx),
                "d" if !k.modifiers.shift => self.step(false, false, cx),
                "m" => {
                    self.prefs.muted = !self.prefs.muted;
                    self.apply_volume();
                }
                "left" => self.seek(self.position - 5.),
                "right" => self.seek(self.position + 5.),
                "f2" if !e.is_held => {
                    if let Some(i) = self.queue.random(k.modifiers.shift) {
                        self.start(i, 0., false, cx);
                    }
                }
                "?" => self.popup = Some(Popup::Shortcuts),
                "/" if k.modifiers.shift => self.popup = Some(Popup::Shortcuts),
                "home" | "end" | "pageup" | "pagedown" if !self.order.is_empty() => {
                    let at = self.selected.unwrap_or(0);
                    let step = ((self.height() - 220.) / 78.).max(1.) as usize;
                    let max = self.order.len() - 1;
                    let next = match key {
                        "home" => 0,
                        "end" => max,
                        "pageup" => at.saturating_sub(step),
                        _ => (at + step).min(max),
                    };
                    self.selected = Some(next);
                    self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                }
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
        self.changed(cx);
    }
    pub(super) fn pointer(&mut self, p: Point<Pixels>, cx: &mut Cx) {
        self.activity = Instant::now();
        if self.hidden {
            self.hidden = false;
            cx.notify();
        }
        let Some(drag) = self.drag else { return };
        match drag {
            Drag::Scrollbar(target, grab) => self.scroll_drag(target, grab, p.y),
            Drag::List | Drag::Settings => {
                let list = matches!(drag, Drag::List);
                let x = f32::from(p.x) / self.zoom;
                let width = if self.prefs.list_left == list {
                    x
                } else {
                    self.width() - x
                };
                if list {
                    self.prefs.list_width = self.panel_width(true, width);
                } else {
                    self.prefs.settings_width = self.panel_width(false, width);
                }
            }
            Drag::Seek => {
                self.preview = Some(slider_ratio(
                    Bounds::new(point(px(0.), px(0.)), self.viewport),
                    p.x,
                    8.,
                    self.zoom,
                ))
            }
            Drag::Volume(b) => {
                self.prefs.volume = slider_ratio(b, p.x, 6., self.zoom) as f64;
                self.prefs.muted = false;
                self.apply_volume();
            }
            Drag::Caption { start, offset } => {
                let delta = p - start;
                if offset.is_some() || f32::from(delta.x).hypot(f32::from(delta.y)) > 4. * self.zoom
                {
                    self.drag = Some(Drag::Caption {
                        start,
                        offset: Some(delta),
                    });
                }
            }
            Drag::Value(b, range) => self.adjust(range, slider_ratio(b, p.x, 16., self.zoom), cx),
            Drag::Color(b, i, channel) => {
                self.adjust_color(i, channel, slider_ratio(b, p.x, 16., self.zoom))
            }
        }
        cx.notify();
    }
    fn release(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Cx) {
        if let Some(drag) = self.drag {
            self.pointer(e.position, cx);
            if let Some(Drag::Caption {
                offset: Some(_), ..
            }) = self.drag
            {
                let b = self.stage_bounds.get();
                let x = ratio(b, e.position.x);
                let y = ((e.position.y - b.top()) / b.size.height.max(px(1.))).clamp(0., 1.);
                let (position, ax, ay) = nearest_caption(x, y);
                let size = self.motion.caption.bounds.get().size;
                let edge = px(self.caption_edge() * self.zoom);
                let bottom = if self.fullscreen && ay == 1. {
                    px(self.transport_height() * self.motion.transport.fraction * self.zoom)
                } else {
                    px(0.)
                };
                let origin = point(
                    b.left() + edge + (b.size.width - edge * 2. - size.width) * ax,
                    b.top() + edge + (b.size.height - edge * 2. - size.height) * ay - bottom,
                );
                self.motion.caption.settle(origin, cx);
                self.prefs.caption_position = position.into();
            }
            self.drag = None;
            if matches!(drag, Drag::Seek)
                && let Some(f) = self.preview.take()
            {
                self.seek(self.duration * f as f64);
            }
            self.changed(cx);
        }
    }
}
fn nearest_caption(x: f32, y: f32) -> (&'static str, f32, f32) {
    [
        ("top-left", 0., 0.),
        ("top-center", 0.5, 0.),
        ("top-right", 1., 0.),
        ("right-center", 1., 0.5),
        ("bottom-right", 1., 1.),
        ("bottom-center", 0.5, 1.),
        ("bottom-left", 0., 1.),
        ("left-center", 0., 0.5),
    ]
    .into_iter()
    .min_by(|(_, ax, ay), (_, bx, by)| {
        let distance = |a: f32, b: f32| (x - a).powi(2) + (y - b).powi(2);
        distance(*ax, *ay).total_cmp(&distance(*bx, *by))
    })
    .unwrap()
}

impl Render for Music {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.viewport = w.viewport_size();
        self.fullscreen = w.is_fullscreen();
        w.set_rem_size(px(16. * self.zoom));
        let t = self.theme();
        self.input_colors.set(InputColors {
            caret: t.text,
            selection: t.selection,
        });
        let small = self.small();
        let left = self.prefs.list_left;
        self.update_motion(w, cx);
        let show_list = self.motion.list.fraction > 0.;
        let tools = self.motion.settings.fraction > 0.;
        let (show_left, show_right) = if left {
            (show_list, tools)
        } else {
            (tools, show_list)
        };
        let mut work = div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when(small, |d| {
                d.flex_col()
                    .gap(r(10.))
                    .pt(r(13.))
                    .px(r(if self.width() <= 400. { 13. } else { 20. }))
            });
        if !small && show_left {
            work = work.child(self.side_panel(left, w, cx));
        }
        work = work.child(self.stage(w, cx));
        if small {
            work = work.child(self.list(w, cx));
            if tools {
                let inset = 13. - 24. * (1. - self.motion.settings.fraction);
                work = work.child(
                    self.settings(cx)
                        .opacity(self.motion.settings.opacity)
                        .when(left, |d| d.right(r(inset)))
                        .when(!left, |d| d.left(r(inset))),
                );
            }
        } else if show_right {
            work = work.child(self.side_panel(!left, w, cx));
        }
        let mut root = col()
            .id("player")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family("Nunito Sans 12pt ExtraLight 12pt")
            .text_size(r(16.))
            .line_height(r(22.))
            .text_color(rgb(0xf6f3f8))
            .bg(t.app)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(
                cx.listener(|this, e: &MouseMoveEvent, _, cx| this.pointer(e.position, cx)),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .child(work);
        if self.motion.transport.fraction > 0. {
            let hidden = r(self.transport_height() * (self.motion.transport.fraction - 1.));
            root = root.child(
                self.transport(cx)
                    .opacity(self.motion.transport.opacity)
                    .when(!self.fullscreen, |d| d.mb(hidden))
                    .when(self.fullscreen, |d| {
                        d.absolute().bottom(hidden).left_0().right_0().occlude()
                    }),
            );
        }
        if let Some(message) = &self.error {
            root = root.child(
                row()
                    .absolute()
                    .left(r(if small { 15. } else { 32. }))
                    .right(r(if small { 15. } else { 32. }))
                    .bottom(r(
                        self.transport_height() * self.motion.transport.fraction + 10.
                    ))
                    .occlude()
                    .gap(r(10.))
                    .py(r(12.))
                    .px(r(16.))
                    .rounded(r(8.))
                    .border_1()
                    .border_color(t.accent.opacity(0.32))
                    .shadow_lg()
                    .bg(rgb(0x42283a))
                    .text_color(rgb(0xf4c7dc))
                    .child(div().flex_1().min_w_0().child(message.clone()))
                    .child(labelled_icon(
                        "dismiss",
                        "X",
                        "Dismiss",
                        16.,
                        cx,
                        |s, _, _| s.error = None,
                    )),
            );
        }
        if self.zoom_until.is_some() {
            root = root.child(
                row()
                    .absolute()
                    .left_0()
                    .right_0()
                    .justify_center()
                    .child(
                        div()
                            .rounded_full()
                            .bg(t.muted)
                            .border_1()
                            .border_color(t.border)
                            .text_color(rgb(0xf8e9f4))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .px(r(12.))
                            .py(r(8.))
                            .shadow_lg()
                            .child(format!("Zoom {:.0}%", 100. * self.zoom)),
                    )
                    .with_animation("zoom-in", fade(160), |d, f| {
                        d.opacity(f).top(r(13. + f * 5.))
                    }),
            );
        }
        if let Some(menu) = self.popup {
            root = root.child(self.overlay(menu, w, cx).with_animation(
                "popup-in",
                fade(if matches!(menu, Popup::Song(_)) {
                    120
                } else {
                    140
                }),
                move |d, f| {
                    d.opacity(f)
                        .when(matches!(menu, Popup::Song(_)), |d| d.mt(r(-3. * (1. - f))))
                },
            ));
        }
        root
    }
}
