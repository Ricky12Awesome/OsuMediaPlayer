//! Controls shared by every screen. Each reads the theme itself, so a caller only
//! says what the control is for.
use super::*;

#[derive(IntoElement)]
struct Glyph {
    path: SharedString,
    n: f32,
    transform: Transformation,
}
impl RenderOnce for Glyph {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.path)
            .size(r(self.n))
            .flex_shrink_0()
            .text_color(w.text_style().color)
            .with_transformation(self.transform)
    }
}
fn icon_path(name: &str) -> SharedString {
    format!("{name}.svg").into()
}
/// An icon in the color of the text around it.
pub(super) fn glyph(name: &str, n: f32) -> impl IntoElement {
    Glyph {
        path: icon_path(name),
        n,
        transform: Transformation::default(),
    }
}
pub(super) fn chevron(n: f32, open: f32) -> impl IntoElement {
    Glyph {
        path: icon_path("ChevronDown"),
        n,
        transform: Transformation::rotate(radians(open * std::f32::consts::PI)),
    }
}
pub(super) fn spinner(name: &str, n: f32, color: Hsla) -> impl IntoElement {
    svg()
        .size(r(n))
        .flex_shrink_0()
        .path(icon_path(name))
        .text_color(color)
        .with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(1500),
            Transformation::default(),
        ))
}

struct Hint(SharedString);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        // Tooltips are drawn outside the player, so nothing here is inherited.
        div()
            .font_family(FONT)
            .small()
            .max_w(r(320.))
            .px(r(9.))
            .py(r(5.))
            .rounded(r(7.))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .text_color(t.text)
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

/// The base of everything clickable.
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
        .rounded(r(8.))
        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
            cx.stop_propagation();
            this.activity = Instant::now();
            w.focus(&this.focus, cx);
            action(this, w, cx);
            cx.notify();
        }))
}

/// The fill of a control that is visible at rest.
fn fill_color(t: Theme, hover: f32) -> Hsla {
    mix(t.field, t.track, 0.5 * hover)
}

/// An icon button. The label is both its tooltip and its accessible name.
pub(super) fn icon(
    id: impl Into<ElementId>,
    name: &str,
    n: f32,
    label: impl Into<SharedString>,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let t = theme(cx);
    let path = icon_path(name);
    let label = label.into();
    let d = button(id, cx, action)
        .aria_label(label.clone())
        .tooltip(hint(label))
        .size(r(32.))
        .text_color(t.dim);
    animate(d, false, move |mut d, f| {
        let base = d.text_style().color.unwrap_or(t.dim);
        let scale = 1. - 0.06 * f.press;
        d.bg(t.hover.opacity(f.hover))
            .text_color(mix(base, t.text, f.hover))
            .child(Glyph {
                path,
                n,
                transform: Transformation::scale(size(scale, scale)),
            })
    })
}
/// Shows an icon button as switched on.
pub(super) fn toggled(d: Control, on: bool, cx: &Cx) -> Control {
    let t = theme(cx);
    d.colors(on, move |mut d, f| {
        let off = d.text_style().color.unwrap_or(t.dim);
        d.text_color(mix(off, mix(t.accent, t.bright, f.hover), f.selected))
            .bg(mix(
                t.hover.opacity(f.hover),
                t.accent.opacity(0.13 + 0.07 * f.hover),
                f.selected,
            ))
    })
}

/// A compact filter or menu trigger. It takes the accent while it has an effect.
pub(super) fn pill(d: Stateful<Div>, active: bool, cx: &Cx) -> Control {
    let t = theme(cx);
    let d = d
        .h(r(30.))
        .px(r(10.))
        .gap(r(6.))
        .small()
        .font_weight(FontWeight::SEMIBOLD);
    animate(d, active, move |d, f| {
        d.text_color(mix(mix(t.dim, t.text, f.hover), t.bright, f.selected))
            .bg(mix(
                fill_color(t, f.hover),
                t.accent.opacity(0.15 + 0.06 * f.hover),
                f.selected,
            ))
    })
}

/// A labelled button. `primary` and `danger` recolor it without changing its size.
pub(super) fn action(
    label: &'static str,
    symbol: &str,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let t = theme(cx);
    let d = button(label, cx, f)
        .h(r(36.))
        .min_w_0()
        .px(r(14.))
        .gap(r(8.))
        .text_color(t.text)
        .font_weight(FontWeight::SEMIBOLD)
        .when(!symbol.is_empty(), |d| d.child(glyph(symbol, 15.)))
        .child(div().min_w_0().truncate().child(label));
    animate(d, false, move |d, f| d.bg(fill_color(t, f.hover)))
}
pub(super) fn primary(d: Control, cx: &Cx) -> Control {
    let t = theme(cx);
    d.text_color(t.on_accent)
        .colors(false, move |d, f| d.bg(mix(t.accent, t.bright, f.hover)))
}
pub(super) fn danger(d: Control, cx: &Cx) -> Control {
    let t = theme(cx);
    d.text_color(white()).colors(false, move |d, f| {
        d.bg(mix(t.danger, white(), 0.12 * f.hover))
    })
}
/// A quiet action that is only text until the pointer reaches it.
pub(super) fn text_button(
    label: &'static str,
    cx: &Cx,
    f: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let t = theme(cx);
    let d = button(label, cx, f)
        .h(r(28.))
        .px(r(8.))
        .gap(r(5.))
        .small()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label);
    animate(d, false, move |d, f| {
        d.text_color(mix(t.dim, t.text, f.hover))
            .bg(t.hover.opacity(f.hover))
    })
}

pub(super) fn switch(
    label: &'static str,
    on: bool,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let t = theme(cx);
    let d = button(label, cx, action)
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(on.into())
        .justify_start()
        .w(r(36.))
        .h(r(20.))
        .p(r(2.))
        .rounded_full();
    animate(d, on, move |d, f| {
        let off = mix(t.track, t.dim, 0.35 * f.hover);
        d.bg(mix(off, mix(t.accent, t.bright, f.hover), f.selected))
            .child(
                div()
                    .ml(r(16. * f.selected))
                    .size(r(16.))
                    .rounded_full()
                    .bg(mix(t.dim, t.on_accent, f.selected)),
            )
    })
}

/// One choice out of a few that fit side by side.
pub(super) fn segmented<T: Copy + PartialEq + 'static>(
    name: &'static str,
    options: &'static [(T, &'static str)],
    current: T,
    cx: &Cx,
    pick: impl Fn(&mut Music, T, &mut Window, &mut Cx) + Clone + 'static,
) -> Div {
    let t = theme(cx);
    row()
        .flex_shrink_0()
        .p(r(2.))
        .gap(r(2.))
        .rounded(r(9.))
        .bg(t.field)
        .children(options.iter().enumerate().map(|(i, &(value, label))| {
            let pick = pick.clone();
            let on = value == current;
            let d = button((name, i), cx, move |s, w, cx| pick(s, value, w, cx))
                .aria_label(format!("{name}: {label}"))
                .aria_selected(on)
                .flex_1()
                .h(r(28.))
                .px(r(12.))
                .rounded(r(7.))
                .small()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(label);
            animate(d, on, move |d, f| {
                d.text_color(mix(mix(t.dim, t.text, f.hover), t.bright, f.selected))
                    .bg(t.accent.opacity(0.17 * f.selected))
            })
        }))
}

/// The diameter of a slider thumb.
pub(super) const THUMB: f32 = 14.;

pub(super) fn track(fraction: f32, cx: &Cx) -> Div {
    let t = theme(cx);
    div().bg(t.track).child(
        div()
            .h_full()
            .rounded_full()
            .w(relative(fraction))
            .bg(t.accent),
    )
}
/// Drags along `track`. The caller adds the accessible value range.
pub(super) fn slider(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    fraction: f32,
    track: Div,
    cx: &Cx,
    drag: impl Fn(Bounds<Pixels>) -> Drag + 'static,
) -> Control {
    let t = theme(cx);
    let bounds = Rc::new(Cell::default());
    let d = located(row().id(id))
        .role(Role::Slider)
        .aria_label(label)
        .relative()
        .h(r(20.))
        .cursor_pointer()
        .child(read_bounds(bounds.clone()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                w.focus(&s.focus, cx);
                s.commit_edit(cx);
                s.drag = Some(drag(bounds.get()));
                s.pointer(e.position, cx);
            }),
        )
        .child(track.w_full().h(r(4.)).rounded_full().overflow_hidden());
    animate(d, false, move |d, f| {
        let hot = f.hover.max(f.press);
        let n = THUMB - 2. + 2. * hot;
        d.child(
            // The center travels between two inset endpoints, like an HTML range input.
            row()
                .absolute()
                .left(r(THUMB / 2.))
                .right(r(THUMB / 2.))
                .h_full()
                .child(
                    div()
                        .absolute()
                        .left(relative(fraction))
                        .ml(r(-n / 2.))
                        .size(r(n))
                        .rounded_full()
                        .bg(mix(t.pale, white(), hot))
                        .shadow_sm(),
                ),
        )
    })
}
pub(super) fn slider_ratio(b: Bounds<Pixels>, x: Pixels, diameter: f32, zoom: f32) -> f32 {
    let width = px(diameter * zoom).min(b.size.width);
    ((x - b.left() - width / 2.) / (b.size.width - width).max(px(1.))).clamp(0., 1.)
}

pub(super) fn read_bounds(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .inset_0()
        .size_full()
}
