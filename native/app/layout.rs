//! Arranges the stage, the two panels and the transport to suit the window.
//!
//! Landscape windows dock the song list and the settings on either side of the
//! stage. Portrait windows stack the stage on top of them, since song artwork is
//! landscape too.
use super::*;

/// Below this width the transport needs two rows and nothing fits beside the stage.
const NARROW: f32 = 680.;
/// Below this width the settings take the song list's place instead of joining it.
const BOTH_PANELS: f32 = 1180.;
const MIN_STAGE: f32 = 340.;

impl Music {
    pub(super) fn width(&self) -> f32 {
        f32::from(self.viewport.width) / self.zoom
    }
    pub(super) fn height(&self) -> f32 {
        f32::from(self.viewport.height) / self.zoom
    }
    pub(super) fn narrow(&self) -> bool {
        self.width() < NARROW
    }
    pub(super) fn stacked(&self) -> bool {
        self.narrow() || self.height() > self.width()
    }
    fn fits_both_panels(&self) -> bool {
        !self.stacked() && self.width() >= BOTH_PANELS
    }
    /// Whether the song list is on screen, or about to be.
    pub(super) fn list_shown(&self) -> bool {
        // Narrow windows have no button to bring a hidden list back.
        (self.narrow() || !self.prefs.sidebar_hidden)
            && (!self.prefs.settings_open || self.fits_both_panels())
    }
    pub(super) fn show_list(&mut self) {
        self.prefs.sidebar_hidden = false;
        self.prefs.settings_open &= self.fits_both_panels();
    }
    pub(super) fn toggle_list(&mut self) {
        if self.list_shown() {
            // Narrow windows always show it, so this would only surprise later.
            self.prefs.sidebar_hidden |= !self.narrow();
        } else {
            self.show_list();
        }
    }
    /// The space between a panel's edge and its content.
    pub(super) fn gutter(&self) -> f32 {
        if self.narrow() { 12. } else { 16. }
    }
    pub(super) fn transport_height(&self) -> f32 {
        if self.narrow() { 112. } else { 72. }
    }
    /// How much of the transport covers the bottom of the window right now.
    pub(super) fn transport_inset(&self) -> f32 {
        self.transport_height() * self.motion.transport.fraction
    }

    pub(super) fn panel_width(&self, list: bool, preferred: f32) -> f32 {
        let (min, max) = if list {
            prefs::LIST_WIDTH
        } else {
            prefs::SETTINGS_WIDTH
        };
        let other = match (list, self.fits_both_panels()) {
            (true, true) if self.prefs.settings_open => self.prefs.settings_width,
            (false, true) if !self.prefs.sidebar_hidden => self.prefs.list_width,
            _ => 0.,
        };
        preferred.clamp(min, (self.width() - MIN_STAGE - other).clamp(min, max))
    }

    fn divider(&self, list: bool, cx: &Cx) -> Control {
        let t = theme(cx);
        let left = list == self.prefs.list_left;
        let d = div()
            .id(if list {
                "list-divider"
            } else {
                "settings-divider"
            })
            .absolute()
            .top_0()
            .bottom_0()
            .when(left, |d| d.right_0())
            .when(!left, |d| d.left_0())
            .w(r(6.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.drag = Some(if list { Drag::List } else { Drag::Settings });
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        animate(located(d), false, move |d, f| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(left, |d| d.right_0())
                    .when(!left, |d| d.left_0())
                    .w(r(2.))
                    .bg(t.accent.opacity(f.hover.max(f.press))),
            )
        })
    }

    fn side_panel(&self, list: bool, w: &Window, cx: &Cx) -> Option<Div> {
        let t = theme(cx);
        let (motion, width) = if list {
            (&self.motion.list, self.prefs.list_width)
        } else {
            (&self.motion.settings, self.prefs.settings_width)
        };
        if motion.fraction <= 0. {
            return None;
        }
        let left = list == self.prefs.list_left;
        let width = self.panel_width(list, width);
        let content = if list {
            self.list(w, cx)
        } else {
            self.settings(cx)
        };
        // Slide a full-size panel through a clipping viewport, so text and rows
        // keep their geometry while the stage expands or contracts.
        Some(
            div()
                .flex()
                .h_full()
                .w(r(width * motion.fraction))
                .flex_shrink_0()
                .overflow_hidden()
                .opacity(motion.opacity)
                .when(left, |d| d.justify_end())
                .child(
                    content
                        .relative()
                        .h_full()
                        .w(r(width))
                        .flex_shrink_0()
                        .border_color(t.border)
                        .when(left, |d| d.border_r_1())
                        .when(!left, |d| d.border_l_1())
                        .child(self.divider(list, cx)),
                ),
        )
    }

    fn beside(&mut self, w: &Window, cx: &Cx) -> Div {
        let left = self.prefs.list_left;
        let panels = [left, !left].map(|list| self.side_panel(list, w, cx));
        let [before, after] = panels;
        div()
            .flex()
            .children(before)
            .child(self.stage(w, cx).flex_1().h_full())
            .children(after)
    }

    fn above(&mut self, w: &Window, cx: &Cx) -> Div {
        let available = self.height()
            - if self.fullscreen {
                0.
            } else {
                self.transport_inset()
            };
        let stage = (self.width() * 9. / 16.).clamp(180., (available * 0.42).max(180.));
        let below = available - stage;
        let (list, settings) = (&self.motion.list, &self.motion.settings);
        let shown = list.fraction.max(settings.fraction);
        // Settings slide up over the list and leave the stage in view, so changes
        // to the artwork and the visualizer can be seen as they are made.
        let panels = div()
            .relative()
            .w_full()
            .h(r(below * shown))
            .flex_shrink_0()
            .overflow_hidden()
            .when(list.fraction > 0., |d| {
                d.child(
                    self.list(w, cx)
                        .absolute()
                        .top_0()
                        .w_full()
                        .h(r(below))
                        .opacity(list.opacity),
                )
            })
            .when(settings.fraction > 0., |d| {
                d.child(
                    self.settings(cx)
                        .absolute()
                        .top(r(below * (1. - settings.fraction)))
                        .w_full()
                        .h(r(below))
                        .occlude(),
                )
            });
        col()
            .child(self.stage(w, cx).flex_1().w_full())
            .child(panels)
    }

    fn toast(&self, message: &str, cx: &Cx) -> Div {
        let t = theme(cx);
        row()
            .absolute()
            .left_0()
            .right_0()
            .bottom(r(self.transport_inset() + 12.))
            .px(r(12.))
            .justify_center()
            .child(
                row()
                    .occlude()
                    .max_w(r(520.))
                    .min_w_0()
                    .gap(r(10.))
                    .py(r(8.))
                    .pl(r(14.))
                    .pr(r(8.))
                    .rounded(r(12.))
                    .bg(t.raised)
                    .border_1()
                    .border_color(t.border)
                    .shadow(floating())
                    .child(row().text_color(t.bright).child(glyph("CircleAlert", 17.)))
                    .child(div().flex_1().min_w_0().child(message.to_owned()))
                    .child(icon("dismiss", "X", 15., "Dismiss", cx, |s, _, _| {
                        s.error = None
                    })),
            )
    }

    fn zoom_badge(&self, cx: &Cx) -> impl IntoElement + use<> {
        let t = theme(cx);
        row()
            .absolute()
            .left_0()
            .right_0()
            .justify_center()
            .child(
                div()
                    .rounded_full()
                    .bg(t.raised)
                    .border_1()
                    .border_color(t.border)
                    .font_weight(FontWeight::BOLD)
                    .px(r(14.))
                    .py(r(7.))
                    .shadow(floating())
                    .child(format!("Zoom {:.0}%", 100. * self.zoom)),
            )
            .with_animation("zoom-in", fade(160), |d, f| {
                d.opacity(f).top(r(12. + f * 4.))
            })
    }
}

impl Render for Music {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.viewport = w.viewport_size();
        self.fullscreen = w.is_fullscreen();
        // Zooming further would leave less room than the smallest window has.
        let room = self.viewport.width.min(self.viewport.height);
        self.zoom = self.zoom_level.min((f32::from(room) / 360.).max(1.));
        w.set_rem_size(px(16. * self.zoom));
        let t = self.theme();
        cx.set_global(t);
        self.update_motion(w, cx);
        self.update_maps();
        let player = if self.stacked() {
            self.above(w, cx)
        } else {
            self.beside(w, cx)
        };
        let mut root = col()
            .id("player")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family(FONT)
            .body()
            .text_color(t.text)
            .bg(t.app)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(
                cx.listener(|this, e: &MouseMoveEvent, _, cx| this.pointer(e.position, cx)),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .child(player.flex_1().min_h_0().w_full().overflow_hidden());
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
            root = root.child(self.toast(message, cx));
        }
        if self.zoom_until.is_some() {
            root = root.child(self.zoom_badge(cx));
        }
        if let Some(menu) = self.popup {
            root = root.child(self.overlay(menu, cx).with_animation(
                "popup-in",
                fade(140),
                |d, f| d.opacity(f),
            ));
        }
        root
    }
}
