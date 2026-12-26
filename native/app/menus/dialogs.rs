//! The shortcut list and the confirmations, which sit in the middle of the window.
use super::*;

/// The name on a key cap.
fn key_name(key: &'static str, mac: bool) -> &'static str {
    if mac && key == "Ctrl" { "⌘" } else { key }
}

fn key_caps(keys: &'static str, cx: &Cx) -> Div {
    let t = theme(cx);
    let cap = move |key| {
        row()
            .justify_center()
            .h(r(24.))
            .min_w(r(24.))
            .px(r(7.))
            .rounded(r(6.))
            .bg(t.field)
            .small()
            .font_weight(FontWeight::SEMIBOLD)
            .child(key_name(key, cfg!(target_os = "macos")))
    };
    row()
        .flex_shrink_0()
        .gap(r(4.))
        .children(keys.split(' ').map(|key| match key {
            "/" => div().small().text_color(t.faint).child("or"),
            key => cap(key),
        }))
}

impl Music {
    fn dialog(&self, width: f32, cx: &Cx) -> Stateful<Div> {
        surface("popup", cx)
            .rounded(r(16.))
            .p_0()
            .w(r(width.min(self.width() - 2. * MARGIN)))
            .max_h(r(self.height() - 2. * MARGIN))
    }

    pub(super) fn shortcuts(&self, cx: &Cx) -> Stateful<Div> {
        const TWO_COLUMNS: f32 = 700.;
        let t = theme(cx);
        let wide = self.width() >= TWO_COLUMNS + 2. * MARGIN;
        let group = |&(name, shortcuts): &interaction::ShortcutGroup| {
            col()
                .flex_shrink_0()
                .child(
                    div()
                        .mb(r(4.))
                        .small()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.pale)
                        .child(name),
                )
                .children(shortcuts.iter().map(|(label, keys)| {
                    row()
                        .h(r(32.))
                        .gap(r(12.))
                        .justify_between()
                        .child(div().min_w_0().truncate().child(*label))
                        .child(key_caps(keys, cx))
                }))
        };
        let columns = interaction::SHORTCUTS
            .chunks(if wide {
                2
            } else {
                interaction::SHORTCUTS.len()
            })
            .map(|groups| {
                col()
                    .flex_1()
                    .flex_shrink_0()
                    .gap(r(16.))
                    .children(groups.iter().map(group))
            });
        self.dialog(if wide { TWO_COLUMNS } else { 400. }, cx)
            .child(
                row()
                    .flex_shrink_0()
                    .justify_between()
                    .pt(r(14.))
                    .pb(r(10.))
                    .pl(r(20.))
                    .pr(r(12.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .heading()
                            .child("Keyboard shortcuts"),
                    )
                    .child(icon("close-dialog", "X", 16., "Close", cx, |s, _, _| {
                        s.popup = None
                    })),
            )
            .child(
                col()
                    .relative()
                    .child(
                        col()
                            .id("shortcut-rows")
                            .overflow_y_scroll()
                            .track_scroll(&self.shortcuts_scroll)
                            .px(r(20.))
                            .pb(r(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_start()
                                    .gap(r(40.))
                                    .children(columns),
                            ),
                    )
                    .child(self.scrollbar(ScrollTarget::Shortcuts, cx).right(r(4.))),
            )
    }

    /// Asks before resetting the settings, or else before clearing the cache.
    pub(super) fn confirm(&self, reset: bool, cx: &Cx) -> Stateful<Div> {
        let (title, text, verb) = if reset {
            (
                "Reset settings?",
                "Everything goes back to its default, except your osu! folder and favorites.",
                "Reset settings",
            )
        } else {
            (
                "Clear the index cache?",
                "The next refresh reads your whole osu!lazer library again.",
                "Clear cache",
            )
        };
        let confirmed = move |s: &mut Self, w: &mut Window, cx: &mut Cx| {
            s.popup = None;
            if reset {
                s.set(cx, Preferences::reset);
                s.apply_volume();
                s.clear_filters(w, cx);
                return;
            }
            match std::fs::remove_file(library::cache_file(&s.cache)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    s.error = Some(e.to_string());
                }
                _ => s.cache_bytes = 0,
            }
        };
        self.dialog(360., cx)
            .overflow_y_scroll()
            .p(r(20.))
            .child(div().flex_shrink_0().heading().child(title))
            .child(
                div()
                    .flex_shrink_0()
                    .mt(r(6.))
                    .mb(r(20.))
                    .text_color(theme(cx).dim)
                    .child(text),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .justify_end()
                    .flex_wrap()
                    .gap(r(8.))
                    .child(action("Cancel", "", cx, |s, _, _| s.popup = None))
                    .child(danger(action(verb, "", cx, confirmed), cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::key_name;
    use core::prelude::v1::test;

    #[test]
    fn macs_show_the_command_key() {
        assert_eq!(["Ctrl", "F"].map(|key| key_name(key, true)), ["⌘", "F"]);
        assert_eq!(key_name("Ctrl", false), "Ctrl");
    }
}
