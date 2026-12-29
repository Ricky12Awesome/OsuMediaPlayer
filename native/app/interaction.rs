//! Keyboard shortcuts and pointer drags.
use super::*;

/// A heading, then what each shortcut does with its keys.
pub(super) type ShortcutGroup = (&'static str, &'static [(&'static str, &'static str)]);

/// Every shortcut, as the help dialog lists them. Alternatives are separated by a slash.
pub(super) const SHORTCUTS: &[ShortcutGroup] = &[
    (
        "Playback",
        &[
            ("Play or pause", "Space"),
            ("Previous song", "A"),
            ("Next song", "D"),
            ("Seek 5 seconds", "← / →"),
            ("Mute", "M"),
            ("Random song", "F2"),
            ("Previous random song", "Shift F2"),
        ],
    ),
    (
        "Song list",
        &[
            ("Browse songs", "↑ / ↓"),
            ("Play selected song", "Enter"),
            ("Search songs", "Ctrl F"),
            ("Show or hide song list", "Ctrl S"),
        ],
    ),
    (
        "Window",
        &[
            ("Show or hide song title", "Tab"),
            ("Hide controls when idle", "Ctrl E"),
            ("Fullscreen", "F11"),
            ("Zoom in", "Ctrl ="),
            ("Zoom out", "Ctrl -"),
            ("Reset zoom", "Ctrl 0"),
            ("Keyboard shortcuts", "?"),
        ],
    ),
];

const ZOOM_LEVELS: [u16; 17] = [
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
];

impl Music {
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        // A field in the settings takes every key that doesn't finish it.
        if self.edit_key(e, w, cx) || (!self.panel.is_editing(w, cx) && self.shortcut(e, w, cx)) {
            cx.stop_propagation();
            w.prevent_default();
        }
    }

    /// Keys that finish an open settings field or color.
    fn edit_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) -> bool {
        let key = e.keystroke.key.as_str();
        if self.panel.color.is_some() && matches!(key, "escape" | "enter") {
            self.finish_color(key == "enter", cx);
        } else if self.panel.is_editing(w, cx) {
            match key {
                "escape" => self.panel.editing = None,
                "enter" | "tab" => self.commit_edit(cx),
                _ => return false,
            }
        } else {
            return false;
        }
        w.focus(&self.focus, cx);
        cx.notify();
        true
    }

    fn shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) -> bool {
        let modifiers = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let typing = self.search.focus_handle(cx).is_focused(w)
            || self.facets.input.focus_handle(cx).is_focused(w);
        if key == "escape" {
            if self.popup.take().is_some() || typing {
                w.focus(&self.focus, cx);
            } else if self.prefs.settings_open {
                self.prefs.settings_open = false;
            } else if self.fullscreen {
                w.toggle_fullscreen();
            }
        } else if self.popup.is_some() {
            return self.popup_key(key, w, cx);
        } else if key == "f11" {
            w.toggle_fullscreen();
        } else if modifiers.control || modifiers.platform {
            match key {
                "f" | "k" => {
                    self.show_list();
                    self.search.update(cx, |input, cx| input.focus(w, cx));
                }
                "s" => self.toggle_list(),
                "e" => {
                    self.auto_hide = !self.auto_hide;
                    self.hidden = false;
                    self.activity = Instant::now();
                }
                "=" | "+" | "-" | "0" => self.zoom(key),
                "q" => cx.quit(),
                _ => return false,
            }
        } else if matches!(key, "up" | "down" | "enter") {
            let Some(last) = self.order.len().checked_sub(1) else {
                return true;
            };
            let at = self.selected.unwrap_or(0);
            w.focus(&self.focus, cx);
            self.play(
                match key {
                    "up" => at.saturating_sub(1),
                    "down" => (at + 1).min(last),
                    _ => at,
                },
                cx,
            );
        } else if key == "tab" && !modifiers.alt {
            w.focus(&self.focus, cx);
            self.prefs.caption = !self.prefs.caption;
        } else if typing || modifiers.alt {
            return false;
        } else {
            match key {
                "i" => self.set(cx, |p| p.debug = !p.debug),
                "space" if !modifiers.shift => self.toggle(cx),
                "a" if !modifiers.shift => self.step(true, false, cx),
                "d" if !modifiers.shift => self.step(false, false, cx),
                "m" => {
                    self.prefs.muted = !self.prefs.muted;
                    self.apply_volume();
                }
                "left" => self.seek(self.position - 5.),
                "right" => self.seek(self.position + 5.),
                "f2" if !e.is_held => {
                    if let Some(i) = self.queue.random(modifiers.shift) {
                        self.start(i, 0., false, cx);
                    }
                }
                "?" => self.show_popup(Popup::Shortcuts, w, cx),
                "/" if modifiers.shift => self.show_popup(Popup::Shortcuts, w, cx),
                "home" | "end" | "pageup" | "pagedown" => self.browse(key),
                _ => return false,
            }
        }
        self.changed(cx);
        true
    }

    fn zoom(&mut self, key: &str) {
        // Step from what is on screen, which a small window may have limited.
        let mut levels = ZOOM_LEVELS.iter().map(|n| f32::from(*n) / 100.);
        let next = match key {
            "0" => Some(1.),
            "-" => levels.rfind(|n| *n < self.zoom - 0.001),
            _ => levels.find(|n| *n > self.zoom + 0.001),
        };
        self.zoom_level = next.unwrap_or(self.zoom_level);
        self.zoom_until = Some(Instant::now() + Duration::from_millis(1000));
    }

    /// Moves the selection without playing it.
    fn browse(&mut self, key: &str) {
        let Some(last) = self.order.len().checked_sub(1) else {
            return;
        };
        let at = self.selected.unwrap_or(0);
        let list = self.scroll.0.borrow().base_handle.bounds().size.height;
        let page = (f32::from(list) / self.zoom / list::ROW).max(1.) as usize;
        let next = match key {
            "home" => 0,
            "end" => last,
            "pageup" => at.saturating_sub(page),
            _ => (at + page).min(last),
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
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
                let width = self.panel_width(list, width);
                if list {
                    self.prefs.list_width = width;
                } else {
                    self.prefs.settings_width = width;
                }
            }
            Drag::Maps(area) => {
                let height = f32::from(area.bottom() - p.y) / self.zoom;
                let room = f32::from(area.size.height) / self.zoom - maps::SONGS;
                let (min, max) = prefs::MAPS_HEIGHT;
                self.prefs.maps_height = height.min(room).clamp(min, max);
            }
            Drag::Seek => {
                let window = Bounds::new(point(px(0.), px(0.)), self.viewport);
                self.preview = Some(slider_ratio(window, p.x, transport::SCRUBBER, self.zoom));
            }
            Drag::Volume(b) => {
                self.prefs.volume = slider_ratio(b, p.x, THUMB, self.zoom) as f64;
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
            Drag::Value(b, range) => self.adjust(range, slider_ratio(b, p.x, THUMB, self.zoom), cx),
            Drag::Color(b, i, channel) => {
                self.adjust_color(i, channel, slider_ratio(b, p.x, THUMB, self.zoom))
            }
        }
        cx.notify();
    }

    pub(super) fn release(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Cx) {
        if self.drag.is_none() {
            return;
        }
        self.pointer(e.position, cx);
        match self.drag.take() {
            Some(Drag::Caption {
                offset: Some(_), ..
            }) => self.drop_caption(e.position, cx),
            Some(Drag::Seek) => {
                if let Some(f) = self.preview.take() {
                    self.seek(self.duration * f as f64);
                }
            }
            _ => {}
        }
        self.changed(cx);
    }
}
