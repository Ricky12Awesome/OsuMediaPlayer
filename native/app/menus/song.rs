use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::app) enum Submenu {
    Copy,
    Open,
}

const MAIN_WIDTH: f32 = 190.;
const MAIN_HEIGHT: f32 = 14. + 3. * ROW + SEPARATOR;
const SUB_WIDTH: f32 = 225.;
const SEPARATOR: f32 = 11.;

fn separator() -> Div {
    div()
        .flex_shrink_0()
        .my(r(5.))
        .mx(r(4.))
        .h(r(1.))
        .bg(rgba(0xffffff0d))
}

// The parent always stays at the pointer. Flyouts overlap its border by one
// pixel so there's no dead strip between the parent row and the submenu.
fn submenu_bounds(parent: Point<f32>, viewport: Size<f32>, menu: Submenu) -> Bounds<f32> {
    let space_left = parent.x - 8. + 1.;
    let space_right = viewport.width - 8. - (parent.x + MAIN_WIDTH - 1.);
    let opens_left =
        parent.x > viewport.width - 460. && (space_left >= SUB_WIDTH || space_left > space_right);
    // On compact windows use the available side space before overlapping the
    // parent. Keep enough width for the longest action and its icon.
    let space = if opens_left { space_left } else { space_right };
    let width = space.clamp(166., SUB_WIDTH).min(viewport.width - 16.);
    let x = if opens_left {
        parent.x - width + 1.
    } else {
        parent.x + MAIN_WIDTH - 1.
    };
    let (row, height) = match menu {
        Submenu::Copy => (1., 14. + 12. * ROW + 2. * SEPARATOR),
        Submenu::Open => (2., 14. + 4. * ROW),
    };
    let height = height.min(viewport.height - 16.);
    let top = parent.y + 1. + row * ROW + SEPARATOR;
    let above = top + ROW + 12. - height;
    let y = if parent.y > viewport.height - 430.
        && (above >= 8. || top + height > viewport.height - 8.)
    {
        above
    } else {
        top
    };
    Bounds::new(
        point(
            fit(x, width, viewport.width, 8.),
            fit(y, height, viewport.height, 8.),
        ),
        size(width, height),
    )
}

fn item(
    label: &'static str,
    icon: &'static str,
    enabled: bool,
    theme: Theme,
    cx: &Cx,
    action: impl Fn(&mut Music, &mut Window, &mut Cx) + 'static,
) -> Control {
    let d = if enabled {
        button(label, cx, action)
    } else {
        row()
            .id(label)
            .role(Role::Button)
            .aria_disabled(true)
            .cursor_default()
            .tooltip(hint("Unavailable"))
            .rounded(r(6.))
            .opacity(0.38)
    };
    let d = d
        .w_full()
        .flex_shrink_0()
        .h(r(ROW))
        .justify_start()
        .px(r(9.))
        .gap(r(8.))
        .font_weight(FontWeight::SEMIBOLD);
    animate(d, false, move |d, f| {
        let hot = if enabled { f.hover } else { 0. };
        let parent = matches!(label, "Copy" | "Open");
        let text = if enabled {
            mix(rgb(0xba9fc7).into(), theme.pale, hot)
        } else {
            rgb(0x806e8d).into()
        };
        d.text_color(text)
            .when(enabled, |d| {
                d.bg(theme.accent.opacity((0.10 * hot).max(0.17 * f.press)))
            })
            .child(
                row()
                    .w(r(16.))
                    .flex_shrink_0()
                    .text_color(mix(rgb(0xa68bb2).into(), theme.accent, hot))
                    .child(glyph(
                        icon,
                        if parent || label == "Add to queue" {
                            15.
                        } else {
                            14.
                        },
                    )),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when(parent, |d| {
                d.child(
                    row()
                        .text_color(rgb(0x9f82ac))
                        .child(glyph("ChevronRight", 14.)),
                )
            })
    })
}

impl Music {
    pub(super) fn song_menu(&self, index: usize, cx: &Cx) -> Div {
        let t = self.theme();
        let viewport = size(self.width(), self.height());
        let anchor = self.anchor.get().origin;
        let origin = point(
            fit(
                f32::from(anchor.x) / self.zoom,
                MAIN_WIDTH,
                viewport.width,
                8.,
            ),
            fit(
                f32::from(anchor.y) / self.zoom,
                MAIN_HEIGHT,
                viewport.height,
                8.,
            ),
        );
        let mut menu = popover("song-actions", t)
            .absolute()
            .left(r(origin.x))
            .top(r(origin.y))
            .w(r(MAIN_WIDTH))
            .p(r(6.))
            .child(
                item("Add to queue", "ListPlus", true, t, cx, move |s, _, _| {
                    s.queue.pending.push_back(index);
                    s.popup = None;
                })
                .on_mouse_move(cx.listener(|s, _, _, cx| {
                    if s.submenu.take().is_some() {
                        cx.notify();
                    }
                })),
            )
            .child(separator());
        for (label, icon, submenu) in [
            ("Copy", "Copy", Submenu::Copy),
            ("Open", "ExternalLink", Submenu::Open),
        ] {
            menu = menu.child(
                item(label, icon, true, t, cx, move |s, _, _| {
                    s.submenu = Some(submenu);
                })
                .highlighted(self.submenu == Some(submenu))
                .on_mouse_move(cx.listener(move |s, _, _, cx| {
                    if s.submenu != Some(submenu) {
                        s.submenu = Some(submenu);
                        cx.notify();
                    }
                })),
            );
        }
        let layer = div().absolute().inset_0().child(menu);
        let Some(submenu) = self.submenu else {
            return layer;
        };
        let bounds = submenu_bounds(origin, viewport, submenu);
        let flyout = popover(
            if submenu == Submenu::Copy {
                "song-copy"
            } else {
                "song-open"
            },
            t,
        )
        .absolute()
        .left(r(bounds.left()))
        .top(r(bounds.top()))
        .w(r(bounds.size.width))
        .max_h(r(bounds.size.height))
        .overflow_y_scroll()
        .p(r(6.))
        .child(self.song_submenu(index, submenu, cx));
        layer.child(flyout)
    }

    fn song_submenu(&self, index: usize, submenu: Submenu, cx: &Cx) -> Div {
        let t = self.theme();
        let song = &self.songs[index];
        let copy = submenu == Submenu::Copy;
        let text = |label, icon, value: Option<String>| {
            let value = value.filter(|s| !s.is_empty());
            item(label, icon, value.is_some(), t, cx, move |s, _, cx| {
                if let Some(value) = &value {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                    s.popup = None;
                }
            })
        };
        let mut sub = col().flex_shrink_0();
        if copy {
            sub = sub
                .child(text("Title", "Text", Some(song.title.clone())))
                .child(text("Title Unicode", "Text", song.title_unicode.clone()))
                .child(text("Artist", "Text", Some(song.artist.clone())))
                .child(text("Artist Unicode", "Text", song.artist_unicode.clone()))
                .child(separator());
        } else {
            let id = song.online_id;
            sub = sub.child(item(
                "Listing",
                "ExternalLink",
                id.is_some(),
                t,
                cx,
                move |s, _, cx| {
                    if let Some(id) = id {
                        cx.open_url(&format!("https://osu.ppy.sh/beatmapsets/{id}"));
                        s.popup = None;
                    }
                },
            ));
        }
        for (label, icon, path_label, hash, name) in [
            (
                "Audio",
                "FileAudio",
                "Audio path",
                Some(song.audio_hash.as_str()),
                &song.audio_name,
            ),
            (
                "Background",
                "FileImage",
                "Background path",
                song.background_hash.as_deref(),
                &song.background_name,
            ),
            (
                "Video",
                "FileVideo",
                "Video path",
                song.video_hash.as_deref(),
                &song.video_name,
            ),
        ] {
            let path = hash.and_then(|hash| media_path(&self.root, hash));
            let file = path.clone();
            let name = name.clone();
            sub = sub.child(item(label, icon, file.is_some(), t, cx, move |s, _, cx| {
                if let Some(path) = file.clone() {
                    s.popup = None;
                    let name = name.clone();
                    let job = cx.background_executor().spawn(async move {
                        if copy {
                            crate::debug::copy_media(&path, &name)
                        } else {
                            open::that_detached(path).map_err(Into::into)
                        }
                    });
                    cx.spawn(async move |this, cx| {
                        if let Err(error) = job.await {
                            let _ = this.update(cx, |s, cx| {
                                s.error = Some(error.to_string());
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }));
            if copy {
                sub = sub.child(text(
                    path_label,
                    "Link2",
                    path.map(|p| p.to_string_lossy().into_owned()),
                ));
            }
        }
        if copy {
            sub = sub
                .child(separator())
                .child(text(
                    "Online Id",
                    "Hash",
                    song.online_id.map(|id| id.to_string()),
                ))
                .child(text("MD5 Hash", "Hash", song.md5_hash.clone()));
        }
        sub
    }
}

#[cfg(test)]
mod tests {
    use super::{MAIN_WIDTH, Submenu, submenu_bounds};
    use gpui::{Bounds, point, size};

    #[test]
    fn flyouts_align_with_their_row_and_fit_near_window_edges() {
        let viewport = size(1440., 920.);
        let copy = submenu_bounds(point(1201., 289.), viewport, Submenu::Copy);
        assert_eq!(copy, Bounds::new(point(977., 333.), size(225., 420.)));
        let open = submenu_bounds(point(1201., 289.), viewport, Submenu::Open);
        assert_eq!(open, Bounds::new(point(977., 365.), size(225., 142.)));
        let above = submenu_bounds(point(10., 784.), viewport, Submenu::Copy);
        assert_eq!(above.left(), 199.);
        assert_eq!(above.bottom(), 872.);
        for width in [360., 390., 520.] {
            for x in [8., (width - MAIN_WIDTH) / 2., width - MAIN_WIDTH - 8.] {
                let compact = submenu_bounds(point(x, 240.), size(width, 380.), Submenu::Copy);
                assert!(compact.left() >= 8. && compact.right() <= width - 8.);
                assert!(compact.top() >= 8. && compact.bottom() <= 372.);
                assert!(compact.left() >= x + 100. || compact.right() <= x + 90.);
            }
        }
    }
}
