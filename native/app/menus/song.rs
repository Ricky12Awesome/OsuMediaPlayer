//! The context menu of a song.
use super::*;
use anyhow::{Context as _, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::app) enum Submenu {
    Copy,
    Open,
}

const WIDTH: f32 = 180.;
const SUB_WIDTH: f32 = 200.;
/// The rows that open a submenu, in the order of its variants.
const PARENTS: [(&str, Submenu); 2] = [("Copy", Submenu::Copy), ("Open", Submenu::Open)];

/// What a submenu row does with the song.
#[derive(Clone)]
enum Target {
    Text(String),
    File {
        path: PathBuf,
        name: String,
    },
    /// The text in a file.
    Contents(PathBuf),
    Open(PathBuf),
    Url(String),
}
/// A label, and its target if the song has it.
type Entry = (&'static str, Option<Target>);

fn height(rows: usize, groups: usize) -> f32 {
    FRAME + ROW * rows as f32 + SEPARATOR * (groups - 1) as f32
}

/// Where a submenu fits beside its parent, in line with the row at `row`.
fn flyout(parent: Point<f32>, row: usize, height: f32, window: Size<f32>) -> Option<Point<f32>> {
    // The borders overlap, so the pointer crosses no gap on its way there.
    let right = parent.x + WIDTH - 1.;
    let left = parent.x - SUB_WIDTH + 1.;
    let x = if right + SUB_WIDTH + MARGIN <= window.width {
        right
    } else if left >= MARGIN {
        left
    } else {
        return None;
    };
    let y = parent.y + ROW + SEPARATOR + ROW * row as f32;
    Some(point(x, fit(y, height, window.height)))
}

impl Music {
    fn submenu_groups(&self, index: usize, submenu: Submenu) -> Vec<Vec<Entry>> {
        let song = &self.songs[index];
        let text = |value: Option<&String>| {
            value
                .filter(|value| !value.is_empty())
                .map(|value| Target::Text(value.clone()))
        };
        let video = self.prefs.video(song).map(|video| &video.file);
        let files = [
            (["Audio", "Audio path"], Some(&song.audio)),
            (
                ["Background", "Background path"],
                self.prefs.background(song),
            ),
            (["Video", "Video path"], video),
            (["Storyboard", "Storyboard path"], song.storyboard.as_ref()),
        ]
        .map(|(labels, asset)| {
            let path = asset.and_then(|asset| media_path(&self.root, &asset.hash));
            let name = asset.map(|asset| asset.name.clone()).unwrap_or_default();
            (labels, path, name)
        });
        let md5 = match self.prefs.picked(song) {
            Some(map) => Some(&map.hash),
            None => song.md5_hash.as_ref(),
        };
        match submenu {
            Submenu::Copy => vec![
                vec![
                    ("Title", text(Some(&song.title))),
                    ("Unicode title", text(song.title_unicode.as_ref())),
                    ("Artist", text(Some(&song.artist))),
                    ("Unicode artist", text(song.artist_unicode.as_ref())),
                ],
                files
                    .into_iter()
                    .flat_map(|([file, location], path, name)| {
                        let shown = path.as_ref().map(|path| path.display().to_string());
                        let target = |path| match file {
                            "Storyboard" => Target::Contents(path),
                            _ => Target::File { path, name },
                        };
                        [
                            (file, path.map(target)),
                            (location, shown.map(Target::Text)),
                        ]
                    })
                    .collect(),
                vec![
                    (
                        "Online ID",
                        song.online_id.map(|id| Target::Text(id.to_string())),
                    ),
                    ("MD5 hash", text(md5)),
                ],
            ],
            Submenu::Open => {
                let page = song
                    .online_id
                    .map(|id| Target::Url(format!("https://osu.ppy.sh/beatmapsets/{id}")));
                let files = files.map(|([label, _], path, _)| (label, path.map(Target::Open)));
                vec![vec![("Beatmap page", page)], files.into()]
            }
        }
    }

    /// The targets the cursor can reach. Rows the song has no value for are skipped.
    fn submenu_targets(&self, index: usize, submenu: Submenu) -> impl Iterator<Item = Target> {
        self.submenu_groups(index, submenu)
            .into_iter()
            .flatten()
            .filter_map(|(_, target)| target)
    }

    pub(super) fn song_rows(&self, index: usize) -> usize {
        match self.submenu {
            Some(submenu) => self.submenu_targets(index, submenu).count(),
            None => 1 + PARENTS.len(),
        }
    }

    pub(super) fn pick_song_row(&mut self, index: usize, cx: &mut Cx) {
        if let Some(submenu) = self.submenu {
            let target = self.submenu_targets(index, submenu).nth(self.cursor);
            if let Some(target) = target {
                self.run_target(target, cx);
            }
        } else if self.cursor == 0 {
            self.enqueue(index);
        } else {
            self.step_submenu(true);
        }
    }

    /// Moves the keyboard into the submenu under the cursor, or back out of it.
    pub(super) fn step_submenu(&mut self, into: bool) {
        match (self.submenu, into) {
            (None, true) => {
                if let Some((_, submenu)) = self.cursor.checked_sub(1).and_then(|i| PARENTS.get(i))
                {
                    self.submenu = Some(*submenu);
                    self.cursor = 0;
                }
            }
            (Some(open), false) => {
                self.submenu = None;
                self.cursor = 1 + open as usize;
            }
            // The pointer opened it, so the keyboard has yet to enter.
            (Some(_), true) if self.cursor == NOWHERE => self.cursor = 0,
            _ => {}
        }
    }

    fn enqueue(&mut self, index: usize) {
        self.queue.pending.push_back(index);
        self.popup = None;
    }

    fn run_target(&mut self, target: Target, cx: &mut Cx) {
        self.popup = None;
        let job = match target {
            Target::Text(text) => {
                return cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            Target::Url(url) => return cx.open_url(&url),
            Target::File { path, name } => cx.background_executor().spawn(async move {
                crate::debug::copy_media(&path, &name)?;
                Ok(None)
            }),
            Target::Contents(path) => cx.background_executor().spawn(async move {
                let bytes =
                    std::fs::read(&path).with_context(|| format!("Opening {}", path.display()))?;
                Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
            }),
            Target::Open(path) => cx.background_executor().spawn(async move {
                open::that_detached(path)?;
                Ok(None)
            }),
        };
        cx.spawn(async move |this, cx| {
            let result: Result<Option<String>> = job.await;
            let _ = this.update(cx, |s, cx| match result {
                Ok(Some(text)) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                Ok(None) => {}
                Err(error) => {
                    // The alternate form includes the cause.
                    s.error = Some(format!("{error:#}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The menu, and the open submenu beside it. Where a window is too narrow for
    /// both, the submenu takes the menu's place and starts with a way back.
    pub(super) fn song_menu(&self, index: usize, cx: &Cx) -> Vec<Stateful<Div>> {
        let window = size(self.width(), self.height());
        let pointer = self.anchor.get().origin.map(|n| f32::from(n) / self.zoom);
        let at = |width, height| {
            point(
                fit(pointer.x, width, window.width),
                fit(pointer.y, height, window.height),
            )
        };
        let panel = |id, origin: Point<f32>, width: f32, rows: Stateful<Div>| {
            surface(id, RADIUS, cx)
                .absolute()
                .left(r(origin.x))
                .top(r(origin.y))
                .w(r(width))
                .max_h(r(window.height - 2. * MARGIN))
                .child(rows)
        };
        let origin = at(WIDTH, height(3, 2));
        let open = self.submenu.map(|submenu| {
            let groups = self.submenu_groups(index, submenu);
            let rows = groups.iter().map(Vec::len).sum::<usize>();
            let height = height(rows, groups.len());
            let beside = flyout(origin, submenu as usize, height, window);
            (submenu, rows, groups, beside)
        });
        if let Some((submenu, rows, groups, None)) = open {
            let origin = at(SUB_WIDTH, height(rows + 1, groups.len() + 1));
            let label = PARENTS[submenu as usize].0;
            let back = option("back", label, false, cx, |s, _, _| s.step_submenu(false))
                .aria_label("Back")
                // Moves the arrow in front of the label.
                .flex_row_reverse()
                .child(chevron(14., 0.5));
            let rows = scrolling().child(back).child(separator(cx));
            let rows = self.submenu_rows(rows, groups, cx);
            return vec![panel("song-submenu", origin, SUB_WIDTH, rows)];
        }
        let rows = self.parent_rows(index, origin, cx);
        let menu = panel("song-actions", origin, WIDTH, rows);
        let submenu = open.and_then(|(_, _, groups, beside)| {
            let rows = self.submenu_rows(scrolling(), groups, cx);
            Some(panel("song-submenu", beside?, SUB_WIDTH, rows))
        });
        [menu].into_iter().chain(submenu).collect()
    }

    fn parent_rows(&self, index: usize, origin: Point<f32>, cx: &Cx) -> Stateful<Div> {
        let t = theme(cx);
        // Pointing at a row only opens its submenu if that covers nothing.
        let hover = flyout(origin, 0, 0., size(self.width(), self.height())).is_some();
        let point_at = |d: Control, position: usize, submenu: Option<Submenu>| {
            let lit = match self.submenu {
                None => self.cursor == position,
                open => open == submenu,
            };
            d.highlighted(lit)
                .on_mouse_move(cx.listener(move |s, _, _, cx| {
                    let open = submenu.filter(|_| hover);
                    let cursor = if open.is_some() { NOWHERE } else { position };
                    if s.submenu != open || (open.is_none() && s.cursor != cursor) {
                        s.submenu = open;
                        s.cursor = cursor;
                        cx.notify();
                    }
                }))
        };
        let enqueue = point_at(
            option("Add to queue", "Add to queue", false, cx, move |s, _, _| {
                s.enqueue(index)
            }),
            0,
            None,
        );
        scrolling()
            .child(enqueue)
            .child(separator(cx))
            .children(PARENTS.iter().enumerate().map(|(i, &(label, submenu))| {
                let d = option(label, label, false, cx, move |s, _, _| {
                    s.submenu = Some(submenu);
                    s.cursor = NOWHERE;
                })
                .child(row().text_color(t.faint).child(glyph("ChevronRight", 14.)));
                point_at(d, i + 1, Some(submenu))
            }))
    }

    fn submenu_rows(
        &self,
        mut rows: Stateful<Div>,
        groups: Vec<Vec<Entry>>,
        cx: &Cx,
    ) -> Stateful<Div> {
        let mut position = 0;
        for (i, group) in groups.into_iter().enumerate() {
            if i > 0 {
                rows = rows.child(separator(cx));
            }
            for (label, target) in group {
                let missing = target.is_none();
                let d = option(label, label, false, cx, move |s, _, cx| {
                    if let Some(target) = target.clone() {
                        s.run_target(target, cx);
                    }
                });
                rows = rows.child(if missing {
                    d.disabled(true).tooltip(hint("This song has none"))
                } else {
                    position += 1;
                    self.option_cursor(d, position - 1, cx)
                });
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::{MARGIN, SUB_WIDTH, WIDTH, flyout};
    use core::prelude::v1::test;
    use gpui::{point, size};

    #[test]
    fn submenus_open_beside_their_row_or_not_at_all() {
        let window = size(1440., 920.);
        let right = flyout(point(300., 200.), 0, 420., window).unwrap();
        assert_eq!(right, point(300. + WIDTH - 1., 243.));
        let left = flyout(point(1201., 200.), 1, 142., window).unwrap();
        assert_eq!(left, point(1201. - SUB_WIDTH + 1., 275.));
        // One that would leave the window slides up along its parent.
        let low = flyout(point(300., 784.), 0, 420., window).unwrap();
        assert_eq!(low.y + 420., 920. - MARGIN);
        for x in [12., 90., 198.] {
            assert_eq!(flyout(point(x, 240.), 0, 420., size(390., 844.)), None);
        }
    }
}
