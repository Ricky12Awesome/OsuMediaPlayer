//! Scrollbars. GPUI scrolls the content; these draw and drag the thumb.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum ScrollTarget {
    Library,
    Maps,
    Settings(usize),
    Shortcuts,
    Facets,
}

impl Music {
    fn handle(&self, target: ScrollTarget) -> ScrollHandle {
        match target {
            ScrollTarget::Shortcuts => self.shortcuts_scroll.clone(),
            ScrollTarget::Library => self.scroll.0.borrow().base_handle.clone(),
            ScrollTarget::Maps => self.maps.scroll.0.borrow().base_handle.clone(),
            ScrollTarget::Facets => self.facets.scroll.0.borrow().base_handle.clone(),
            ScrollTarget::Settings(i) => self.panel.scroll[i].clone(),
        }
    }
    /// Sits against the right edge of the nearest positioned parent.
    pub(super) fn scrollbar(&self, target: ScrollTarget, cx: &Cx) -> Div {
        let handle = self.handle(target);
        let color = theme(cx).track;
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
