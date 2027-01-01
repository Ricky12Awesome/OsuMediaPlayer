use super::{
    Chart, Music, Options, Popup, Sort, menus::Submenu, prefs::CaptionPosition, visualizer,
};
use gpui::{
    Bounds, ElementId, Focusable, HeadlessAppContext as Headless, InputEvent, KeyDownEvent,
    Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    WindowHandle, point, prelude::*, px, size,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

type Win = WindowHandle<Music>;

thread_local! {
    static PLACED: RefCell<HashMap<ElementId, Bounds<Pixels>>> = RefCell::default();
}

pub(super) fn locate(id: ElementId) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, _| {
            PLACED.with_borrow_mut(|placed| placed.insert(id, bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}
fn find(id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
    let id = id.into();
    PLACED.with_borrow(|placed| placed.get(&id).copied())
}
/// Where the control with this id was last drawn.
pub(super) fn placed(id: impl Into<ElementId>) -> Bounds<Pixels> {
    let id = id.into();
    find(id.clone()).unwrap_or_else(|| panic!("{id:?} is not on screen"))
}

pub(super) fn draw(cx: &mut Headless, win: Win) {
    cx.run_until_parked();
    PLACED.with_borrow_mut(HashMap::clear);
    cx.update_window(win.into(), |_, w, cx| w.draw(cx).clear(cx))
        .unwrap();
}
fn dispatch(cx: &mut Headless, win: Win, event: impl InputEvent) {
    cx.update_window(win.into(), |_, w, cx| {
        w.dispatch_event(event.to_platform_input(), cx);
    })
    .unwrap();
    draw(cx, win);
}
pub(super) fn move_mouse(cx: &mut Headless, win: Win, x: f32, y: f32) {
    let event = MouseMoveEvent {
        position: point(px(x), px(y)),
        ..Default::default()
    };
    dispatch(cx, win, event);
}
fn button_down(cx: &mut Headless, win: Win, position: Point<Pixels>, button: MouseButton) {
    let event = MouseDownEvent {
        position,
        button,
        click_count: 1,
        ..Default::default()
    };
    dispatch(cx, win, event);
}
fn button_up(cx: &mut Headless, win: Win, position: Point<Pixels>, button: MouseButton) {
    let event = MouseUpEvent {
        position,
        button,
        click_count: 1,
        ..Default::default()
    };
    dispatch(cx, win, event);
}
fn click(cx: &mut Headless, win: Win, at: Point<Pixels>, button: MouseButton) {
    move_mouse(cx, win, at.x.into(), at.y.into());
    button_down(cx, win, at, button);
    button_up(cx, win, at, button);
}
pub(super) fn press(cx: &mut Headless, win: Win, id: impl Into<ElementId>) {
    click(cx, win, placed(id).center(), MouseButton::Left);
}
pub(super) fn press_right(cx: &mut Headless, win: Win, id: impl Into<ElementId>) {
    click(cx, win, placed(id).center(), MouseButton::Right);
}
fn key(cx: &mut Headless, win: Win, key: &'static str) {
    let event = KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    dispatch(cx, win, event);
}
pub(super) fn wait_for_library(cx: &mut Headless, win: Win) {
    let start = Instant::now();
    while win.update(cx, |s, _, _| s.loading).unwrap() {
        assert!(start.elapsed().as_secs() < 10, "Import took too long");
        std::thread::sleep(Duration::from_millis(1));
        cx.run_until_parked();
    }
}

struct Player {
    cx: Headless,
    win: Win,
    _cache: tempfile::TempDir,
}

impl Player {
    /// Opens the synthetic library without a playback clock that could advance between clicks.
    fn open(width: f32, height: f32) -> Self {
        Self::start(width, height, false)
    }
    fn start(width: f32, height: f32, playback: bool) -> Self {
        let cache = tempfile::tempdir().unwrap();
        let mut startup = super::Startup::prepare(Options {
            library: Some(std::path::absolute("tests/environment").unwrap()),
            cache: Some(cache.path().into()),
            headless: true,
            mute: true,
        });
        if !playback {
            startup.playback = None;
        }
        let mut cx = Headless::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(crate::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let win = cx
            .open_window(size(px(width), px(height)), |w, cx| {
                cx.new(|cx| Music::new(w, cx, startup))
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(win.into(), 1.);
        wait_for_library(&mut cx, win);
        let mut player = Self {
            cx,
            win,
            _cache: cache,
        };
        player.draw();
        player.draw();
        player
    }
    fn draw(&mut self) {
        draw(&mut self.cx, self.win);
    }
    fn press(&mut self, id: impl Into<ElementId>) {
        press(&mut self.cx, self.win, id);
    }
    /// Presses and releases before the next frame, unlike `press`.
    fn tap(&mut self, id: impl Into<ElementId>) {
        let position = placed(id).center();
        self.update(|_, w, cx| {
            let down = MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            let up = MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            w.defer(cx, move |w, cx| {
                w.dispatch_event(down.to_platform_input(), cx);
                w.dispatch_event(up.to_platform_input(), cx);
            });
        });
        self.draw();
        self.draw();
    }
    fn key(&mut self, name: &'static str) {
        key(&mut self.cx, self.win, name);
    }
    fn resize(&mut self, width: f32, height: f32) {
        self.update(|_, w, _| w.resize(size(px(width), px(height))));
        self.cx
            .simulate_window_scale_factor_change(self.win.into(), 1.);
        self.draw();
        self.draw();
    }
    fn advance(&mut self, ms: u64) {
        self.cx.advance_clock(Duration::from_millis(ms));
        self.draw();
    }
    fn update<R>(
        &mut self,
        f: impl FnOnce(&mut Music, &mut gpui::Window, &mut super::Cx) -> R,
    ) -> R {
        self.win
            .update(&mut self.cx, |s, w, cx| {
                cx.notify();
                f(s, w, cx)
            })
            .unwrap()
    }
    fn read<R>(&mut self, f: impl FnOnce(&Music) -> R) -> R {
        self.win.update(&mut self.cx, |s, _, _| f(s)).unwrap()
    }
    /// The frame as tightly packed RGBA rows.
    fn pixels(&mut self) -> image::RgbaImage {
        let shot = self.cx.capture_screenshot(self.win.into()).unwrap();
        let size = shot.size();
        let mut bytes = shot.into_bytes();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes).unwrap()
    }
}

#[test]
fn losing_focus_does_not_limit_playback_frames() {
    // Headless draws bypass GPUI's frame pacer, so check the actual player window options.
    let player = crate::player_window_options(Default::default());
    let defaults = gpui::WindowOptions::default();
    assert_eq!(player.inactive_frame_interval, None);
    assert_eq!(
        player.low_power_frame_interval,
        defaults.low_power_frame_interval
    );
    assert_eq!(
        player.thermal_frame_interval,
        defaults.thermal_frame_interval
    );
}

#[test]
fn closing_saves_preferences_before_waiting_for_playback() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let config = directory.path().join("player.json");
    let startup = super::Startup::prepare(Options {
        library: Some(directory.path().to_owned()),
        cache: Some(directory.path().join("cache")),
        headless: true,
        mute: true,
    });
    let updates = startup.playback.as_ref().unwrap().1.clone();
    let mut cx = Headless::with_asset_source(
        gpui_platform::current_text_system(),
        Arc::new(crate::Assets),
    );
    cx.update(crate::init);
    let win = cx.open_window(size(px(900.), px(700.)), |w, cx| {
        cx.new(|cx| Music::new(w, cx, startup))
    })?;
    win.update(&mut cx, |s, w, cx| {
        s.config = Some(config.clone());
        s.prefs.volume = 0.23;
        s.changed(cx);
        w.remove_window();
    })?;
    // The headless dispatcher hasn't run the background cleanup task yet.
    assert!(!updates.is_closed());
    assert_eq!(super::Preferences::load(&config).volume, 0.23);
    cx.run_until_parked();
    assert!(updates.is_closed());
    Ok(())
}

#[test]
fn slider_input_follows_thumb_centers_at_every_zoom() {
    for diameter in [6., 8., 16.] {
        for zoom in [0.75, 1., 1.25, 2.] {
            let bounds = Bounds::new(
                point(px(17.), px(10.)),
                size(px(200. * zoom), px(24. * zoom)),
            );
            let ratio = |x| super::slider_ratio(bounds, x, diameter, zoom);
            let inset = px(diameter * zoom / 2.);
            assert_eq!(ratio(bounds.left() - px(1.)), 0.);
            assert_eq!(ratio(bounds.left() + inset), 0.);
            assert_eq!(ratio(bounds.center().x), 0.5);
            assert_eq!(ratio(bounds.right() - inset), 1.);
            assert_eq!(ratio(bounds.right() + px(1.)), 1.);
        }
    }
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn filters_narrow_the_list_and_keep_their_menu_in_place() {
    let mut p = Player::open(1440., 920.);
    p.press("tags");
    let origin = p.read(|s| {
        assert_eq!(s.popup, Some(Popup::Tags));
        assert!(s.query.tag_all);
        assert_eq!(s.cursor, 0);
        s.anchor.get().bottom_left()
    });
    // Choosing options resizes the trigger, which must not move the menu.
    p.press(("Match", 1usize));
    p.press(("facet", 0usize));
    p.press(("facet", 1usize));
    p.read(|s| {
        assert_eq!(s.query.tags, ["fixture", "azure"]);
        assert!(!s.query.tag_all);
        assert_eq!(s.popup, Some(Popup::Tags));
        assert_eq!(s.anchor.get().bottom_left(), origin);
    });
    p.press(("Match", 0usize));
    p.press("all-facets");
    p.read(|s| {
        assert!(s.query.tags.is_empty() && s.query.tag_all);
        assert_eq!(s.anchor.get().bottom_left(), origin);
    });
    p.key("down");
    p.key("enter");
    p.read(|s| {
        assert_eq!(s.query.tags, ["fixture"]);
        assert_eq!(s.order.len(), 4);
    });
    p.key("escape");
    p.press("Clear filters");
    p.read(|s| assert!(s.query.tags.is_empty() && !s.loading));

    p.press("sort");
    p.key("up");
    p.read(|s| {
        assert_eq!(s.popup, Some(Popup::Sort));
        assert_eq!(s.cursor, 0);
    });
    p.key("end");
    p.key("down");
    p.read(|s| {
        assert_eq!(s.cursor, Sort::ALL.len() - 1);
        assert_eq!(s.prefs.sort, Sort::Title);
    });
    p.key("escape");

    let second = p.read(|s| s.order[1]);
    p.press(("favorite", second));
    p.read(|s| {
        assert_eq!(s.prefs.favorites.len(), 1);
        assert!(
            !s.playing,
            "favoriting must not play the row under the heart"
        );
    });
    p.press("only-favorites");
    p.read(|s| assert_eq!(s.order.as_slice(), [second]));
    p.press("only-favorites");

    p.key("ctrl-f");
    p.update(|s, w, cx| {
        assert!(s.search.focus_handle(cx).is_focused(w));
    });
    search(&mut p, "Azure");
    p.read(|s| {
        assert_eq!(s.order.len(), 1);
        assert_eq!(s.songs[s.order[0]].title, "Azure Orbit");
    });
}

fn search(p: &mut Player, text: &'static str) {
    p.update(|s, _, cx| {
        s.search.update(cx, |input, cx| {
            input.content = text.into();
            cx.notify();
        })
    });
    p.cx.run_until_parked();
    p.advance(200);
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn maps_belong_to_the_selected_song_and_stay_picked() {
    let mut p = Player::open(1440., 920.);
    let background = |s: &Music| s.prefs.background(s.song().unwrap()).unwrap().name.clone();
    let listed = |p: &mut Player| p.read(|s| s.maps.listed.clone());
    assert_eq!(listed(&mut p), [0, 1, 2]);
    p.press(("map", 2usize));
    p.read(|s| {
        assert!(s.playing);
        assert_eq!(background(s), "set-3/insane.png");
    });
    // The maps share the audio, so it goes on while the artwork changes.
    let generation = p.read(|s| s.generation);
    p.update(|s, _, _| s.position = 4.);
    p.press(("map", 0usize));
    p.read(|s| {
        assert!(s.playing);
        assert_eq!((s.position, s.generation), (4., generation));
        assert_eq!(background(s), "set-3/background.png");
    });
    p.key("space");
    p.press(("map", 2usize));
    p.read(|s| assert!(s.playing && s.position == 4.));

    p.press(("song", 1usize));
    assert_eq!(listed(&mut p), [0]);
    // Browsing back shows the maps of a song that isn't playing. Picking one plays it.
    p.key("home");
    assert_eq!(listed(&mut p), [0, 1, 2]);
    p.read(|s| assert_eq!(s.song().unwrap().title, "Coral Circuit"));
    p.press(("map", 1usize));
    p.read(|s| {
        let song = s.song().unwrap();
        assert_eq!(song.title, "Azure Orbit");
        assert_eq!(s.prefs.picked(song).unwrap().name, "Hard");
    });
    p.press(("song", 1usize));
    p.press(("song", 0usize));
    p.read(|s| assert_eq!(s.prefs.picked(s.song().unwrap()).unwrap().name, "Hard"));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn searching_narrows_the_maps_with_the_songs() {
    let mut p = Player::open(1440., 920.);
    p.press(("song", 1usize));
    let state = |p: &mut Player| p.read(|s| (s.order.len(), s.maps.listed.clone()));
    // The playing song has no such map, so the first song that does is selected.
    search(&mut p, "insane");
    assert_eq!(state(&mut p), (1, vec![2]));
    p.press(("map", 0usize));
    p.read(|s| {
        let song = s.song().unwrap();
        assert_eq!(song.title, "Azure Orbit");
        assert_eq!(s.prefs.picked(song).unwrap().name, "Insane");
    });
    search(&mut p, "azure stars<5");
    assert_eq!(state(&mut p), (1, vec![0, 1]));
    // Without results the current song keeps the panel, and all of its maps.
    search(&mut p, "no such map");
    assert_eq!(state(&mut p), (0, vec![0, 1, 2]));
    search(&mut p, "");
    assert_eq!(state(&mut p), (4, vec![0, 1, 2]));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn the_map_panel_can_be_resized_hidden_and_turned_off() {
    let mut p = Player::open(1440., 920.);
    let top = |_: &mut Player| placed("maps-divider").top();
    let drag = |p: &mut Player, by: f32| {
        let from = placed("maps-divider").center();
        button_down(&mut p.cx, p.win, from, MouseButton::Left);
        let to = from + point(px(0.), px(by));
        move_mouse(&mut p.cx, p.win, to.x.into(), to.y.into());
        button_up(&mut p.cx, p.win, to, MouseButton::Left);
        p.draw();
    };
    let before = top(&mut p);
    drag(&mut p, -100.);
    assert!((top(&mut p) - before + px(100.)).abs() < px(5.));
    // Neither side can be dragged away.
    drag(&mut p, 2000.);
    let shortest = super::prefs::MAPS_HEIGHT.0;
    p.read(|s| assert_eq!(s.prefs.maps_height, shortest));
    drag(&mut p, -2000.);
    assert!(top(&mut p) > placed(("song", 0usize)).bottom());
    let tallest = p.read(|s| s.prefs.maps_height);

    p.press("maps-header");
    p.read(|s| assert!(s.prefs.maps_hidden && s.prefs.maps_height == tallest));
    assert!(find(("map", 0usize)).is_none() && find("maps-divider").is_none());
    assert!(find(("song", 3usize)).is_some());

    // A height from a large window leaves both lists usable in the smallest one.
    p.press("maps-header");
    p.resize(360., 580.);
    let (song, map) = (placed(("song", 0usize)), placed(("map", 0usize)));
    assert!(song.bottom() <= placed("maps-header").top());
    assert!(map.bottom() <= placed("play").top());

    p.resize(1440., 920.);
    p.press("settings");
    p.press("Maps under the song list");
    p.read(|s| assert!(!s.prefs.maps));
    assert!(find("maps-header").is_none() && find(("map", 0usize)).is_none());
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn long_tag_lists_page_and_follow_the_window() {
    let mut p = Player::open(1440., 920.);
    p.update(|s, _, _| {
        s.tags = (0..40_423)
            .map(|i| (format!("a very long tag name {i}"), 4_864))
            .collect();
    });
    p.draw();
    p.press("tags");
    let origin = p.read(|s| s.anchor.get().bottom_left());
    for name in ["pagedown", "pagedown", "enter"] {
        p.key(name);
    }
    p.read(|s| assert_eq!(s.query.tags, ["a very long tag name 15"]));
    p.resize(1320., 920.);
    p.read(|s| {
        assert_eq!(
            s.anchor.get().bottom_left(),
            origin - point(px(120.), px(0.))
        )
    });
    p.press("all-facets");
    p.read(|s| assert!(s.query.tags.is_empty()));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn menus_and_dialogs_stay_inside_every_window() {
    let mut p = Player::open(390., 844.);
    p.update(|s, _, _| {
        s.tags = (0..500)
            .map(|i| (format!("tag {i} ").repeat(9), i))
            .collect();
        s.queue.pending = (0..40).map(|i| i % 4).collect();
    });
    for (width, height, zoom) in [
        (360., 580., 1.),
        (390., 844., 1.),
        (390., 844., 1.5),
        (900., 700., 1.),
        (1440., 920., 1.),
        (1440., 920., 2.),
    ] {
        p.resize(width, height);
        p.update(|s, _, _| s.zoom_level = zoom);
        p.draw();
        let check = |id: &'static str| {
            let b = placed(id);
            assert!(
                b.left() >= px(11.)
                    && b.top() >= px(11.)
                    && b.right() <= px(width - 11.)
                    && b.bottom() <= px(height - 11.),
                "{id} leaves a {width}x{height} window at {zoom}: {b:?}"
            );
        };
        for id in ["tags", "collection", "sort", "queue"] {
            p.press(id);
            p.draw();
            check("popup");
            // Pressing beside the menu closes it, without pressing what is there.
            click(&mut p.cx, p.win, point(px(3.), px(3.)), MouseButton::Left);
            assert!(p.read(|s| s.popup.is_none()), "{id}");
        }
        for popup in [Popup::Shortcuts, Popup::Reset, Popup::Cache] {
            p.update(|s, w, cx| s.show_popup(popup, w, cx));
            p.draw();
            check("popup");
            p.key("escape");
            assert!(p.read(|s| s.popup.is_none()), "{popup:?}");
        }
        for x in [1., width / 2., width - 1.] {
            for submenu in [None, Some(Submenu::Copy), Some(Submenu::Open)] {
                p.update(|s, w, cx| {
                    let pointer = point(px(x), px(height - 1.));
                    s.anchor.set(Bounds::new(pointer, Default::default()));
                    s.show_popup(Popup::Song(0), w, cx);
                    s.submenu = submenu;
                });
                p.draw();
                let (menu, sub) = (find("song-actions"), find("song-submenu"));
                assert_eq!(sub.is_some(), submenu.is_some());
                if menu.is_some() {
                    check("song-actions");
                }
                if let Some(sub) = sub {
                    check("song-submenu");
                    // It never hides the menu it belongs to.
                    assert!(menu.is_none_or(|menu| {
                        menu.right() <= sub.left() + px(3.) || sub.right() <= menu.left() + px(3.)
                    }));
                }
                p.key("escape");
            }
        }
    }
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn menus_follow_the_keyboard() {
    let mut p = Player::open(390., 844.);
    let find_tag = |p: &mut Player, text: &'static str| {
        p.update(|s, _, cx| {
            s.facets.input.update(cx, |input, cx| {
                input.content = text.into();
                cx.notify();
            })
        });
        p.draw();
    };
    // Enter takes the first match, and does nothing when there is none.
    p.press("tags");
    find_tag(&mut p, "azure");
    p.key("enter");
    p.read(|s| assert_eq!(s.query.tags, ["azure"]));
    find_tag(&mut p, "no such tag");
    p.key("enter");
    p.read(|s| assert_eq!(s.query.tags, ["azure"]));
    find_tag(&mut p, "");
    p.press("all-facets");
    p.read(|s| assert!(s.query.tags.is_empty()));
    p.key("escape");

    // The current field turns around, another one starts in its own direction.
    p.press("sort");
    p.key("enter");
    p.read(|s| assert!(s.prefs.sort == Sort::Title && s.prefs.descending));
    p.press("sort");
    p.key("down");
    p.key("enter");
    p.read(|s| assert!(s.prefs.sort == Sort::Artist && !s.prefs.descending));

    // A phone has no space beside the menu, so the submenu takes its place.
    press_right(&mut p.cx, p.win, ("song", 0usize));
    let copy = placed("Copy").center();
    move_mouse(&mut p.cx, p.win, copy.x.into(), copy.y.into());
    p.read(|s| assert_eq!(s.submenu, None));
    p.press("Copy");
    p.read(|s| assert_eq!(s.submenu, Some(Submenu::Copy)));
    assert!(find("Add to queue").is_none());
    p.press("back");
    p.read(|s| assert_eq!((s.submenu, s.cursor), (None, 1)));
    p.key("right");
    let title = p.read(|s| s.songs[s.order[0]].title.clone());
    p.key("enter");
    p.read(|s| assert!(s.popup.is_none()));
    let copied = p.cx.update(|cx| cx.read_from_clipboard()).unwrap();
    assert_eq!(copied.text(), Some(title));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn songs_with_a_storyboard_copy_its_text() {
    let mut p = Player::open(1440., 920.);
    let copied = |p: &mut Player| p.cx.update(|cx| cx.read_from_clipboard());
    let copy = |p: &mut Player, title: &str| {
        let at = p.read(|s| s.order.iter().position(|&i| s.songs[i].title == title));
        press_right(&mut p.cx, p.win, ("song", at.unwrap()));
        p.press("Copy");
        p.press("Storyboard");
        p.read(|s| s.popup.is_some())
    };
    // Without one, the row does nothing and the menu stays open.
    assert!(copy(&mut p, "Coral Circuit"));
    p.key("escape");
    assert!(!copy(&mut p, "Emerald Current"));
    let start = Instant::now();
    while copied(&mut p).is_none() && start.elapsed() < Duration::from_secs(5) {
        p.draw();
    }
    let text = copied(&mut p).and_then(|item| item.text()).unwrap();
    assert!(text.starts_with("[Events]\nSprite,Foreground,"), "{text}");
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn playing_queueing_and_seeking() {
    let mut p = Player::open(1440., 920.);
    let title = |p: &mut Player| p.read(|s| s.song().unwrap().title.clone());
    assert_eq!(title(&mut p), "Azure Orbit");
    p.press(("song", 1usize));
    assert_eq!(title(&mut p), "Coral Circuit");
    p.read(|s| assert!(s.playing));
    p.key("space");
    p.read(|s| assert!(!s.playing));

    press_right(&mut p.cx, p.win, ("song", 2usize));
    p.read(|s| assert!(matches!(s.popup, Some(Popup::Song(_)))));
    let anchor = p.read(|s| s.anchor.get().origin);
    for (id, submenu) in [
        ("Copy", Some(Submenu::Copy)),
        ("Open", Some(Submenu::Open)),
        ("Add to queue", None),
    ] {
        let at = placed(id).center();
        move_mouse(&mut p.cx, p.win, at.x.into(), at.y.into());
        p.read(|s| {
            assert_eq!(s.submenu, submenu);
            assert_eq!(s.anchor.get().origin, anchor);
        });
    }
    p.key("enter");
    p.read(|s| assert_eq!(s.queue.pending.len(), 1));
    p.press("next");
    assert_eq!(title(&mut p), "Emerald Current");

    let seek = placed("seek").center();
    click(&mut p.cx, p.win, seek, MouseButton::Left);
    p.read(|s| assert!((s.position - s.duration * 0.5).abs() < 0.05));
    // The playback position keeps its own label beside the time under the pointer.
    move_mouse(&mut p.cx, p.win, f32::from(seek.x) + 1., seek.y.into());
    let (current, hovered) = (placed("current-time"), placed("hovered-time"));
    assert!(current.right() <= hovered.left() || current.left() >= hovered.right());
    button_down(&mut p.cx, p.win, seek, MouseButton::Left);
    assert!(find("current-time").is_some() && find("hovered-time").is_none());
    button_up(&mut p.cx, p.win, seek, MouseButton::Left);
    move_mouse(&mut p.cx, p.win, 720., 300.);
    assert!(find("current-time").is_none() && find("hovered-time").is_none());

    p.update(|s, _, _| s.queue.pending.extend([0, 1]));
    p.draw();
    p.press("queue");
    p.press(("remove", 0usize));
    p.read(|s| assert_eq!(s.queue.pending, [1]));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn settings_apply_colors_only_when_confirmed_and_scroll_to_the_end() {
    let mut p = Player::open(1440., 920.);
    p.press("settings");
    p.read(|s| assert!(s.prefs.settings_open));
    p.press(("Settings", 1usize));
    p.read(|s| assert!(s.panel.visualizer));
    for (finish, color) in [("escape", "#aa88ff"), ("enter", "#000000")] {
        p.update(|s, w, cx| {
            s.show_popup(Popup::Color(1), w, cx);
            s.adjust_color(1, 2, 0.);
        });
        p.draw();
        p.key(finish);
        p.read(|s| assert_eq!(s.prefs.visualizer.color2, color));
    }
    for (width, height) in [(1440., 920.), (390., 844.)] {
        p.resize(width, height);
        for tab in [0, 1] {
            p.update(|s, _, _| s.panel.visualizer = tab == 1);
            p.draw();
            p.draw();
            p.read(|s| {
                let scroll = &s.panel.scroll[tab];
                let content = scroll.bounds_for_item(0).unwrap();
                assert!(scroll.max_offset().y > px(0.));
                assert!(content.bottom() - scroll.max_offset().y <= scroll.bounds().bottom());
            });
        }
    }
}

fn type_value(p: &mut Player, id: &'static str, text: &'static str) {
    p.press(id);
    p.update(|s, _, cx| {
        assert!(s.panel.editing.is_some(), "{id} is not being edited");
        s.panel
            .editor
            .update(cx, |input, _| input.content = text.into());
    });
    p.draw();
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn typed_values_are_checked_and_stay_with_their_setting() {
    // Large enough to show every option without scrolling.
    let mut p = Player::open(2400., 2300.);
    p.update(|s, w, _| {
        // Fields only notice that they lost focus in the active window.
        w.activate_window();
        s.prefs.settings_open = true;
        s.panel.visualizer = true;
    });
    p.draw();
    for (text, width) in [
        ("40", 40.),
        (" 55 % ", 55.),
        ("900", 100.),
        ("-3", 10.),
        ("wide", 10.),
        ("", 10.),
        ("inf", 10.),
    ] {
        type_value(&mut p, "edit-Bar width-0", text);
        p.key("enter");
        p.read(|s| {
            assert_eq!(s.prefs.visualizer.bar_width, width, "{text:?}");
            assert!(s.panel.editing.is_none());
        });
    }
    type_value(&mut p, "edit-Bar width-0", "70");
    p.key("escape");
    p.read(|s| assert_eq!(s.prefs.visualizer.bar_width, 10.));

    // Restoring the defaults includes a value that is still being typed.
    type_value(&mut p, "edit-Bar width-0", "70");
    p.tap("Restore");
    p.read(|s| assert_eq!(s.prefs.visualizer, visualizer::Settings::default()));

    // Removing a range must not move its unfinished value to the one after it.
    p.press("Audio");
    p.press("Add frequency range");
    let second = p.read(|s| s.prefs.visualizer.frequency_ranges[1].clone());
    assert_eq!((second.min, second.max), (16001., 21001.));
    type_value(&mut p, "edit-Lowest frequency-0", "500");
    p.tap(("remove-range", 0usize));
    p.read(|s| assert_eq!(s.prefs.visualizer.frequency_ranges, [second]));
    assert!(find(("remove-range", 0usize)).is_none(), "one range stays");
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn settings_only_offer_what_has_an_effect() {
    let mut p = Player::open(2400., 2300.);
    p.update(|s, _, _| s.prefs.settings_open = true);
    p.draw();
    let shown = |id: &'static str| find(id).is_some();
    p.press(("Unicode names", 1usize));
    p.read(|s| assert_eq!(s.prefs.discord_unicode, super::prefs::DiscordUnicode::On));
    p.press("Rich Presence");
    assert!(find(("Unicode names", 1usize)).is_none());
    assert!(!shown("slider-Blur amount-0"));
    p.press("Blur background");
    p.press(("choice", 4usize));
    p.read(|s| assert_eq!(s.prefs.blur_style, super::artwork::BlurStyle::Directional));
    assert!(shown("slider-Blur amount-0") && find(("Blur direction", 0usize)).is_some());
    let sliders = || ["slider-Panel opacity-0", "slider-Panel blur-0"].map(shown);
    assert_eq!(sliders(), [true, true]);
    p.update(|s, _, _| s.prefs.panel_opacity = 100.);
    p.draw();
    assert_eq!(sliders(), [true, false]);
    p.press("Background behind panels");
    p.read(|s| assert!(!s.prefs.see_through));
    assert_eq!(sliders(), [false, false]);

    p.press(("Settings", 1usize));
    for group in ["Position", "Audio", "Color", "Performance"] {
        p.press(group);
    }
    use visualizer::{LinePosition, Mode, Style};
    for (style, mode, position, visible, hidden) in [
        (
            Style::Circle,
            Mode::Spectrum,
            LinePosition::Bottom,
            &[
                "slider-Bar width-0",
                "slider-Radius-0",
                "slider-Lowest frequency-0",
            ][..],
            &["Placement", "slider-Padding-0"][..],
        ),
        (
            Style::Ring,
            Mode::Energy,
            LinePosition::Bottom,
            &["slider-Radius-0", "slider-Center offset-0"],
            &[
                "slider-Bar width-0",
                "slider-Lowest frequency-0",
                "Mirror frequencies",
            ],
        ),
        (
            Style::Line,
            Mode::Waveform,
            LinePosition::MiddleVertical,
            &["Placement", "Mirror frequencies"],
            &["slider-Gap-0", "slider-Radius-0", "slider-Center offset-0"],
        ),
    ] {
        p.update(|s, _, _| {
            let v = &mut s.prefs.visualizer;
            (v.style, v.mode, v.line_position) = (style, mode, position);
        });
        p.draw();
        for id in visible {
            assert!(shown(id), "{style:?} needs {id}");
        }
        for id in hidden {
            assert!(!shown(id), "{style:?} has no use for {id}");
        }
    }
    assert!(find(("color", 0usize)).is_none());
    p.press(("Colors", 1usize));
    assert!(find(("color", 1usize)).is_some());

    p.press("Shape");
    assert!(!shown("edit-Bars / bumps-0") && shown("Shape"));
    p.press("Position");
    p.press("Motion");
    assert!(shown("slider-Note impact-0") && shown("slider-Shockwaves-0"));
    p.press("Follow the map");
    p.read(|s| assert!(!s.prefs.visualizer.follow_map));
    assert!(!shown("slider-Note impact-0") && !shown("slider-Shockwaves-0"));
    p.press("Audio visualizer");
    p.read(|s| assert!(!s.prefs.visualizer.enabled));
    assert!(!shown("Shape") && !shown("Style") && shown("Import"));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn settings_fit_every_panel_and_open_the_shortcuts() {
    let mut p = Player::open(2400., 2300.);
    p.update(|s, _, _| {
        s.root = "/a/very/long/path".repeat(20).into();
        s.prefs.settings_width = super::prefs::SETTINGS_WIDTH.0;
        s.prefs.blur_style = super::artwork::BlurStyle::Directional;
        s.prefs.visualizer.color_mode = visualizer::ColorMode::Custom;
    });
    p.press("settings");
    p.press(("Settings", 1usize));
    for group in ["Audio", "Color", "Performance"] {
        p.press(group);
    }
    for (width, height, zoom) in [
        (360., 580., 1.),
        (390., 844., 1.),
        (390., 844., 0.75),
        (390., 844., 1.25),
        (1080., 1920., 1.),
        (900., 700., 1.),
        (1440., 920., 1.),
        (1440., 920., 2.),
    ] {
        p.resize(width, height);
        for tab in [0, 1] {
            p.update(|s, _, _| {
                s.zoom_level = zoom;
                s.panel.visualizer = tab == 1;
            });
            p.draw();
            p.draw();
            let panel = p.read(|s| s.panel.scroll[tab].bounds());
            let general = [
                "library-path".into(),
                "Choose folder".into(),
                "Refresh".into(),
                ("Song list", 1usize).into(),
                ("Unicode names", 0usize).into(),
                ("Unicode names", 2usize).into(),
                "slider-Dim background-0".into(),
                "Blur background".into(),
                "Import".into(),
                "Clear cache".into(),
            ];
            let visual = [
                "Style".into(),
                ("Analyze", 0usize).into(),
                ("Analyze", 2usize).into(),
                "edit-Highest frequency-0".into(),
                ("Frequency scale", 1usize).into(),
                "Add frequency range".into(),
                ("color", 1usize).into(),
                ("Frame rate", 2usize).into(),
                "Import".into(),
                "Restore".into(),
            ];
            let header = ["settings-shortcuts".into(), "settings-close".into()];
            let ids: [ElementId; 10] = if tab == 0 { general } else { visual };
            for id in ids.into_iter().chain(header) {
                let b = placed(id.clone());
                assert!(
                    b.left() >= panel.left() && b.right() <= panel.right(),
                    "{id:?} leaves the panel at {width}x{height}, zoom {zoom}: {b:?} {panel:?}"
                );
            }
        }
    }
    p.press("settings-shortcuts");
    p.read(|s| assert_eq!(s.popup, Some(Popup::Shortcuts)));
    p.key("escape");
    p.press("settings-close");
    p.read(|s| assert!(!s.prefs.settings_open));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn portrait_windows_stack_the_stage_above_one_panel() {
    let mut p = Player::open(390., 844.);
    for (width, height, stacked) in [
        (360., 580., true),
        (390., 844., true),
        (720., 1280., true),
        (1080., 1920., true),
        (900., 760., false),
        (1440., 920., false),
    ] {
        p.resize(width, height);
        let (stage, song) = (p.read(|s| s.stage_bounds.get()), placed(("song", 0usize)));
        assert_eq!(p.read(Music::stacked), stacked, "{width}x{height}");
        if stacked {
            assert_eq!(stage.size.width, px(width));
            assert!(song.top() >= stage.bottom());
        } else {
            assert!(song.left() >= stage.right());
        }
    }

    // Settings cover the list but leave the stage, where their effect shows.
    p.resize(390., 844.);
    let stage = p.read(|s| s.stage_bounds.get());
    p.press("settings");
    p.read(|s| assert_eq!(s.stage_bounds.get(), stage));
    assert!(placed("settings-close").top() >= stage.bottom());
    p.key("ctrl-f");
    p.update(|s, w, cx| {
        assert!(!s.prefs.settings_open, "searching must bring the list back");
        assert!(s.search.focus_handle(cx).is_focused(w));
    });
    // A list hidden in landscape is still reachable without a button for it.
    p.update(|s, _, _| s.prefs.sidebar_hidden = true);
    p.draw();
    assert!(find("sidebar").is_none() && find(("song", 0usize)).is_some());
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn transport_controls_fit_and_stay_centered_at_every_width() {
    let mut p = Player::open(1440., 730.);
    for width in [1440., 1000., 919., 761., 700., 679., 520., 390., 360.] {
        p.resize(width, 730.);
        let ids = [
            "mute",
            "volume",
            "shuffle",
            "previous",
            "play",
            "next",
            "repeat",
            "queue",
            "settings",
            "shortcuts",
            "sidebar",
            "fullscreen",
        ];
        let controls: Vec<_> = ids
            .into_iter()
            .filter_map(|id| find(id).map(|bounds| (id, bounds)))
            .collect();
        assert!(controls.len() >= 10, "{width}: {controls:?}");
        for (i, (id, a)) in controls.iter().enumerate() {
            assert!(
                a.left() >= px(0.) && a.right() <= px(width) && a.bottom() <= px(730.),
                "{id} leaves a {width}px window: {a:?}"
            );
            for (other, b) in &controls[i + 1..] {
                let overlap = a.intersect(b).size;
                assert!(
                    overlap.width <= px(0.5) || overlap.height <= px(0.5),
                    "{id} {a:?} and {other} {b:?} overlap at {width}px"
                );
            }
        }
        let play = placed("play").center().x;
        assert!((play - px(width / 2.)).abs() <= px(1.), "{width}: {play:?}");
        let [previous, next] = ["previous", "next"].map(|id| placed(id).center().x);
        assert!((previous + next - play * 2.).abs() <= px(1.), "{width}");
    }
}

/// Drags the caption from the top left to the middle of the right edge.
fn drag_caption(p: &mut Player) -> Point<Pixels> {
    let (start, stage) = p.read(|s| (s.motion.caption.bounds.get().center(), s.stage_bounds.get()));
    button_down(&mut p.cx, p.win, start, MouseButton::Left);
    let end = point(stage.right() - px(40.), stage.center().y);
    move_mouse(&mut p.cx, p.win, end.x.into(), end.y.into());
    let dragged = p.read(|s| {
        assert!(matches!(
            s.drag,
            Some(super::Drag::Caption {
                offset: Some(_),
                ..
            })
        ));
        assert_eq!(s.prefs.caption_position, CaptionPosition::TopLeft);
        s.motion.caption.bounds.get().origin
    });
    button_up(&mut p.cx, p.win, end, MouseButton::Left);
    p.read(|s| assert_eq!(s.prefs.caption_position, CaptionPosition::RightCenter));
    dragged
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn control_feedback_and_panel_motion() {
    let mut p = Player::open(1440., 920.);
    p.cx.update(|cx| cx.set_reduce_motion(false));
    p.update(|s, _, _| s.prefs.dynamic = false);
    p.advance(300);
    let fill = |p: &mut Player| {
        // Beside the glyph, inside the circle.
        let at = placed("play").center() - point(px(14.), px(0.));
        p.pixels()
            .get_pixel(f32::from(at.x) as u32, f32::from(at.y) as u32)
            .0
    };
    let normal = fill(&mut p);
    let play = placed("play").center();
    move_mouse(&mut p.cx, p.win, play.x.into(), play.y.into());
    p.advance(50);
    let during = fill(&mut p);
    p.advance(150);
    let hover = fill(&mut p);
    assert!(
        normal[1] < during[1] && during[1] < hover[1],
        "{normal:?} {during:?} {hover:?}"
    );
    move_mouse(&mut p.cx, p.win, 800., 500.);
    p.advance(200);
    assert_eq!(fill(&mut p), normal);

    // A plain click on the caption leaves it alone, a drag snaps it to an anchor.
    let caption = p.read(|s| s.motion.caption.bounds.get().center());
    click(&mut p.cx, p.win, caption, MouseButton::Left);
    p.read(|s| assert_eq!(s.prefs.caption_position, CaptionPosition::TopLeft));
    let dragged = drag_caption(&mut p);
    let origin = |p: &mut Player| p.read(|s| s.motion.caption.bounds.get().origin);
    let released = origin(&mut p);
    // Centering an odd-height block can round to an adjacent pixel.
    assert!((released.x - dragged.x).abs() <= px(1.) && (released.y - dragged.y).abs() <= px(1.));
    p.advance(48);
    let during = origin(&mut p);
    p.advance(240);
    let settled = origin(&mut p);
    let between = |a: Pixels, b: Pixels, c: Pixels| (a < b && b < c) || (c < b && b < a);
    assert!(between(settled.x, during.x, dragged.x));

    let stage = |p: &mut Player| p.read(|s| s.stage_bounds.get().size);
    let closed = stage(&mut p);
    p.update(|s, _, _| {
        s.prefs.settings_open = true;
        s.panel.visualizer = true;
    });
    p.draw();
    p.advance(70);
    let opening = stage(&mut p);
    p.advance(250);
    let open = stage(&mut p);
    assert!(between(open.width, opening.width, closed.width));

    // Using a slider ends an open edit instead of leaving a stale number behind.
    for (end, bars) in [(0., 8), (1., 256)] {
        p.press("edit-Bars / bumps-0");
        p.read(|s| assert!(s.panel.editing.is_some()));
        let track = placed("slider-Bars / bumps-0");
        let at = point(
            track.left() + (track.size.width - px(1.)) * end,
            track.center().y,
        );
        click(&mut p.cx, p.win, at, MouseButton::Left);
        p.read(|s| {
            assert_eq!(s.prefs.visualizer.bar_count, bars);
            assert!(s.panel.editing.is_none());
        });
    }

    let hide = |p: &mut Player, hide| {
        p.update(|s, _, _| {
            s.prefs.sidebar_hidden = hide;
            s.hidden = hide;
        });
        p.draw();
    };
    hide(&mut p, true);
    p.advance(80);
    let closing = stage(&mut p);
    assert!(closing.width > open.width && closing.height > open.height);
    // Reversing midway continues from there instead of jumping.
    hide(&mut p, false);
    assert_eq!(stage(&mut p), closing);
    p.advance(300);
    assert_eq!(stage(&mut p), open);

    p.cx.update(|cx| cx.set_reduce_motion(true));
    p.update(|s, _, _| s.prefs.settings_open = false);
    p.draw();
    assert_eq!(stage(&mut p), closed);
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn panels_show_the_background_and_menus_hide_the_songs() {
    let mut p = Player::open(1440., 920.);
    p.update(|s, _, cx| {
        s.prefs.dynamic = false;
        s.prefs.caption = false;
        s.set(cx, |p| p.panel_blur = 0.);
    });
    let show = |p: &mut Player, opacity: f32| {
        p.update(|s, _, _| s.prefs.panel_opacity = opacity);
        p.draw();
        p.pixels()
    };
    let far = |a: &image::RgbaImage, b: &image::RgbaImage, (x, y): (u32, u32)| {
        let (a, b) = (a.get_pixel(x, y), b.get_pixel(x, y));
        (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap()
    };
    // Empty spots on the song list and on the transport.
    let spots = [(1200, 560), (480, 900)];

    p.update(|s, _, _| {
        s.prefs.sidebar_hidden = true;
        s.hidden = true;
    });
    p.draw();
    let bare = p.pixels();
    p.update(|s, _, _| {
        s.prefs.sidebar_hidden = false;
        s.hidden = false;
    });
    let (clear, half, full) = (show(&mut p, 0.), show(&mut p, 50.), show(&mut p, 100.));
    p.update(|s, _, _| s.prefs.see_through = false);
    p.draw();
    let solid = p.pixels();
    for spot in spots {
        // The picture continues where it is without the panels.
        assert!(far(&clear, &bare, spot) <= 3, "{spot:?}");
        assert!(far(&half, &bare, spot) > 10 && far(&half, &solid, spot) > 10);
        assert_eq!(far(&full, &solid, spot), 0, "{spot:?}");
    }
    // Only a background that fills the window needs a video of that size.
    let width = |p: &mut Player| p.read(|s| s.view.unwrap().video.width);
    assert_eq!(width(&mut p), 1000);
    p.update(|s, _, _| s.prefs.see_through = true);
    let list = show(&mut p, 0.);
    assert_eq!(width(&mut p), 1440);

    p.press("sort");
    let (menu, songs) = (placed("popup"), placed(("song", 3usize)));
    let menu_shown = p.pixels();
    // To the right of the labels, where the lengths of the songs are underneath.
    let (left, right) = (menu.right() - px(50.), menu.right() - px(8.));
    let worst = |shot: &image::RgbaImage| {
        let columns = f32::from(left) as u32..f32::from(right) as u32;
        let rows = f32::from(menu.top()) as u32 + 50..f32::from(songs.bottom()) as u32;
        let spots = columns.flat_map(|x| rows.clone().map(move |y| (x, y)));
        spots.map(|spot| far(shot, &bare, spot)).max().unwrap()
    };
    assert!(worst(&list) > 60, "the menu covers no songs");
    assert!(worst(&menu_shown) <= 4, "songs shine through the menu");
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn a_video_fades_in_every_time_it_appears() {
    let mut p = Player::open(1440., 920.);
    p.cx.update(|cx| cx.set_reduce_motion(false));
    for _ in 0..2 {
        p.update(|s, _, _| s.video = Some(super::artwork::backdrop()));
        p.draw();
        assert_eq!(p.read(|s| s.motion.video), 0.);
        p.advance(80);
        let during = p.read(|s| s.motion.video);
        assert!(during > 0. && during < 1.);
        p.advance(200);
        assert_eq!(p.read(|s| s.motion.video), 1.);
        p.update(|s, _, _| s.video = None);
        p.draw();
        assert_eq!(p.read(|s| s.motion.video), 0.);
    }
}

#[test]
#[ignore = "requires the synthetic library, libmpv and a headless graphics adapter"]
fn render_fixture() -> anyhow::Result<()> {
    let start = Instant::now();
    let mut p = Player::start(1440., 920., true);
    eprintln!(
        "Offscreen startup through first library draw: {:.2?}",
        start.elapsed()
    );
    while p.read(|s| s.video.is_none()) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Muted video preview never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
        p.cx.run_until_parked();
    }
    std::fs::create_dir_all("test-results")?;
    for name in [
        "player",
        "tags",
        "collections",
        "sort",
        "queue",
        "context",
        "shortcuts",
        "settings",
        "visualizer",
        "debug",
        "tall",
        "phone",
        "phone-settings",
    ] {
        p.key("escape");
        match name {
            "tags" | "sort" | "queue" => p.press(name),
            "collections" => p.press("collection"),
            "context" => {
                press_right(&mut p.cx, p.win, ("song", 1usize));
                p.press("Copy");
            }
            "shortcuts" => p.key("?"),
            "settings" | "visualizer" => p.update(|s, _, _| {
                s.prefs.settings_open = true;
                s.panel.visualizer = name == "visualizer";
            }),
            "debug" => p.key("i"),
            "tall" => {
                p.key("i");
                p.resize(800., 1200.);
            }
            "phone" => p.resize(390., 844.),
            "phone-settings" => p.press("settings"),
            _ => {}
        }
        p.draw();
        p.draw();
        p.pixels().save(format!("test-results/{name}-native.png"))?;
    }
    p.key("escape");
    p.update(|s, _, cx| {
        s.prefs.caption = false;
        s.set(cx, |p| p.videos = false);
        s.toggle(cx);
    });
    let wait = Instant::now();
    while !p
        .read(|s| s.video.is_none() && s.sound.waveform.iter().any(|sample| sample.abs() > 0.01))
    {
        assert!(
            wait.elapsed().as_secs() < 5,
            "No audio signal from muted libmpv playback"
        );
        std::thread::sleep(Duration::from_millis(10));
        p.cx.run_until_parked();
    }
    // Use a color absent from the blue fixture to check actual painted output.
    for (style, name) in visualizer::Style::ALL {
        p.update(|s, _, _| {
            let v = &mut s.prefs.visualizer;
            v.style = *style;
            v.color_mode = visualizer::ColorMode::Custom;
            v.color1 = "#00ff00".into();
            v.color2 = "#00ff00".into();
            v.line_position = visualizer::LinePosition::MiddleHorizontal;
            v.opacity = 100.;
            v.max_fps = 0;
            v.mode = visualizer::Mode::Waveform;
        });
        p.draw();
        let green = p
            .pixels()
            .pixels()
            .filter(|pixel| pixel[1] > 160 && pixel[0] < 100 && pixel[2] < 100)
            .count();
        assert!(green > 10, "{name} did not paint onto the stage");
    }
    Ok(())
}

#[test]
#[ignore = "requires the synthetic library, libmpv2 and a headless graphics adapter"]
fn storyboards_play_over_the_video_or_the_background() {
    let mut p = Player::start(1440., 920., true);
    // Where the magenta square of the storyboard is, if the stage shows more than artwork.
    let wait = |p: &mut Player, expected: Option<Option<f32>>| {
        let start = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(5));
            p.cx.run_until_parked();
            let square = p.read(|s| {
                let frame = s.video.as_ref()?;
                let width = frame.image.size(0).width.0 as usize;
                let pixels = frame.image.as_bytes(0).unwrap().as_chunks::<4>().0.iter();
                let magenta = pixels
                    .enumerate()
                    .filter(|(_, p)| **p == [255, 0, 255, 255]);
                let columns: Vec<_> = magenta.map(|(at, _)| at % width).collect();
                let center = columns.iter().sum::<usize>() as f32 / columns.len() as f32;
                Some((!columns.is_empty()).then_some(center / width as f32))
            });
            let near = |a: Option<f32>, b: Option<f32>| match (a, b) {
                (Some(a), Some(b)) => (a - b).abs() < 0.02,
                _ => a == b,
            };
            match (square, expected) {
                (None, None) => break,
                (Some(square), Some(expected)) if near(square, expected) => break,
                _ => assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "{square:?} instead of {expected:?}"
                ),
            }
        }
    };
    p.update(|s, _, cx| {
        let index = s.songs.iter().position(|s| s.title == "Emerald Current");
        s.start(index.unwrap(), 5., true, cx);
    });
    wait(&mut p, Some(Some(0.5)));
    p.update(|s, _, cx| s.set(cx, |p| p.storyboards = false));
    wait(&mut p, Some(None));
    p.update(|s, _, cx| s.set(cx, |p| p.videos = false));
    wait(&mut p, None);
    p.update(|s, _, cx| s.set(cx, |p| p.storyboards = true));
    wait(&mut p, Some(Some(0.5)));
    // The song ends where the square is at three quarters of the 4:3 area.
    p.update(|s, _, _| s.seek(9.));
    let covered = p.read(|s| s.view.unwrap().video);
    let scale = (covered.width as f32 / 16.).max(covered.height as f32 / 9.);
    let offset = 128. / 640. * 12. * scale / covered.width as f32;
    wait(&mut p, Some(Some(0.5 + offset)));
    // The next song has none of this.
    p.update(|s, _, cx| {
        let index = s.songs.iter().position(|s| s.title == "Quiet Sky");
        s.start(index.unwrap(), 0., false, cx);
    });
    wait(&mut p, None);
    p.read(|s| assert_eq!(s.error, None));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn the_visualizer_follows_the_picked_map() {
    let mut p = Player::open(1440., 920.);
    let play = |p: &mut Player, title: &str| {
        p.update(|s, _, cx| {
            let at = s.order.iter().position(|&i| s.songs[i].title == title);
            s.play(at.unwrap(), cx);
        });
        p.draw();
        p.draw();
    };
    play(&mut p, "Azure Orbit");
    let hardest = p.read(|s| s.chart.clone());
    assert_ne!(hardest, Chart::tempo(150.));
    p.press(("map", 0usize));
    p.draw();
    let easiest = p.read(|s| s.chart.clone());
    assert!(easiest != hardest && easiest != Chart::tempo(150.));
    // This map has no timing, which leaves only the tempo that osu! lists.
    play(&mut p, "Quiet Sky");
    p.read(|s| assert_eq!(s.chart, Chart::tempo(170.)));
    play(&mut p, "Azure Orbit");
    p.read(|s| assert_eq!(s.chart, easiest));
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn zoom_never_leaves_less_room_than_the_smallest_window() {
    let mut p = Player::open(390., 844.);
    for _ in 0..5 {
        p.key("ctrl-=");
        p.draw();
    }
    assert!((p.read(|s| s.width()) - 360.).abs() < 0.1);
    p.key("ctrl--");
    p.draw();
    assert_eq!(p.read(|s| s.zoom), 1.);
    // A chosen level comes back when the window has room for it again.
    p.key("ctrl-=");
    p.resize(1440., 920.);
    p.draw();
    assert_eq!(p.read(|s| s.zoom), 1.1);
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn a_number_field_keeps_its_keys() {
    let mut p = Player::open(1440., 920.);
    p.update(|s, _, _| s.panel.visualizer = true);
    p.press("settings");
    let state = |s: &Music| {
        let p = &s.prefs;
        let switches = (p.muted, p.debug, p.sidebar_hidden, p.caption);
        (
            s.current,
            s.playing,
            s.popup.is_some(),
            s.auto_hide,
            switches,
        )
    };
    p.press("edit-Bars / bumps-0");
    let before = p.read(state);
    for key in [
        "down", "up", "m", "space", "d", "i", "f2", "?", "ctrl-s", "ctrl-e",
    ] {
        p.key(key);
        assert_eq!(p.read(state), before, "{key}");
        assert!(p.read(|s| s.panel.editing.is_some()), "{key}");
    }
    p.key("escape");
    p.key("m");
    assert_ne!(p.read(state), before);
}

#[test]
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn hiding_the_list_waits_for_a_window_that_can() {
    let mut p = Player::open(390., 844.);
    p.key("ctrl-s");
    assert!(!p.read(|s| s.prefs.sidebar_hidden));
    p.resize(1440., 920.);
    p.key("ctrl-s");
    p.resize(390., 844.);
    p.key("ctrl-s");
    assert!(p.read(|s| s.prefs.sidebar_hidden && s.list_shown()));
}
