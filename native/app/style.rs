use super::*;

// Preserve the shaping engine's glyph clusters while matching the CSS letter spacing.
#[derive(IntoElement)]
pub(super) struct Tracked {
    pub text: SharedString,
    pub spacing: f32,
    pub max_width: Option<Pixels>,
}
impl RenderOnce for Tracked {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let style = w.text_style();
        let font_size = style.font_size.to_pixels(w.rem_size());
        let line_height = w.line_height();
        let run = TextRun {
            len: self.text.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        if self.text.contains('\n') {
            return div().child(self.text).into_any_element();
        }
        let mut line = w
            .text_system()
            .shape_line(self.text.clone(), font_size, &[run], None);
        let mut runs = line.runs.clone();
        let mut advance = px(0.);
        let mut previous = None;
        for run in &mut runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                if previous.is_some_and(|i| i != glyph.index) {
                    advance += font_size * self.spacing;
                }
                previous = Some(glyph.index);
                glyph.position.x += advance;
            }
            run.glyphs = ShapedGlyphs::from_vec(glyphs);
        }
        let width = (line.width + advance).max(px(0.));
        if self.max_width.is_some_and(|max| width > max) {
            return div().child(self.text).into_any_element();
        }
        *line = Arc::new(LineLayout {
            width,
            font_size,
            runs,
            ascent: line.ascent,
            descent: line.descent,
            len: line.len,
        });
        let align = style.text_align;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _ = line.paint(
                    bounds.origin,
                    line_height,
                    align,
                    Some(bounds.size.width),
                    window,
                    cx,
                );
            },
        )
        .h(line_height)
        .w(width)
        .into_any_element()
    }
}

#[derive(Clone, Copy)]
pub(super) enum ScrollTarget {
    Library,
    Settings(usize),
    Shortcuts,
    Facets,
}
impl Music {
    fn handle(&self, target: ScrollTarget) -> ScrollHandle {
        match target {
            ScrollTarget::Shortcuts => self.shortcuts_scroll.clone(),
            ScrollTarget::Library => self.scroll.0.borrow().base_handle.clone(),
            ScrollTarget::Facets => self.filter_scroll.0.borrow().base_handle.clone(),
            ScrollTarget::Settings(i) => self.settings_scroll[i].clone(),
        }
    }
    pub(super) fn scrollbar(&self, target: ScrollTarget, cx: &Cx) -> Div {
        let handle = self.handle(target);
        let color = self.theme().scrollbar;
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(r(5.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let (top, length) = thumb(&handle);
                        if length > px(0.) {
                            let bounds = Bounds::new(
                                point(bounds.left(), top),
                                size(bounds.size.width, length),
                            );
                            w.paint_quad(fill(bounds, color).corner_radii(px(3.)));
                        }
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    let (top, length) = thumb(&s.handle(target));
                    if length <= px(0.) {
                        return;
                    }
                    let grab = if e.position.y >= top && e.position.y <= top + length {
                        e.position.y - top
                    } else {
                        length / 2.
                    };
                    s.drag = Some(Drag::Scrollbar(target, grab));
                    s.pointer(e.position, cx);
                    cx.stop_propagation();
                }),
            )
    }
    pub(super) fn scroll_drag(&self, target: ScrollTarget, grab: Pixels, y: Pixels) {
        let handle = self.handle(target);
        let (_, length) = thumb(&handle);
        let bounds = handle.bounds();
        let fraction =
            ((y - grab - bounds.top()) / (bounds.size.height - length).max(px(1.))).clamp(0., 1.);
        handle.set_offset(point(px(0.), -handle.max_offset().y * fraction));
    }
}
fn thumb(handle: &ScrollHandle) -> (Pixels, Pixels) {
    let bounds = handle.bounds();
    let height = bounds.size.height;
    let max = handle.max_offset().y;
    if max <= px(0.) || height <= px(0.) {
        return (px(0.), px(0.));
    }
    let length = (height * (height / (height + max)))
        .max(px(24.))
        .min(height);
    let top = bounds.top() + (height - length) * (-handle.offset().y / max).clamp(0., 1.);
    (top, length)
}
