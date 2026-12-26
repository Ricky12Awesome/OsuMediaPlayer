use super::menus::Submenu;
use super::{Music, Options, Popup};
use gpui::{HeadlessAppContext, point, prelude::*, px, size};
use std::sync::Arc;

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
#[ignore = "requires the synthetic library and a headless graphics adapter"]
fn render_fixture() -> anyhow::Result<()> {
    let start_app = std::time::Instant::now();
    let directory = tempfile::tempdir()?;
    let startup = super::Startup::prepare(Options {
        library: Some(std::path::absolute("tests/environment").unwrap()),
        cache: Some(directory.path().into()),
        headless: true,
        mute: true,
    });
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_text_system(),
        Arc::new(crate::Assets),
        || {
            let start = std::time::Instant::now();
            let renderer = gpui_platform::current_headless_renderer();
            eprintln!("Offscreen renderer initialization: {:.2?}", start.elapsed());
            renderer
        },
    );
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    eprintln!(
        "Headless GPUI context and fonts: {:.2?}",
        start_app.elapsed()
    );
    let window = cx.open_window(size(px(1440.), px(920.)), |w, cx| {
        cx.new(|cx| Music::new(w, cx, startup))
    })?;
    eprintln!(
        "Offscreen GPUI window creation: {:.2?}",
        start_app.elapsed()
    );
    cx.simulate_window_scale_factor_change(window.into(), 1.0);
    wait_for_library(&mut cx, window);
    std::fs::create_dir_all("test-results")?;
    for (i, name) in [
        "player",
        "settings",
        "visualizer",
        "tags",
        "tags-selected",
        "collections",
        "sort",
        "context",
        "context-copy",
        "context-open",
        "shortcuts",
        "debug",
        "small",
    ]
    .iter()
    .enumerate()
    {
        cx.run_until_parked();
        use MouseButton::{Left, Right};
        match *name {
            "tags" => click(&mut cx, window, 1038., 145., Left),
            "tags-selected" => click(&mut cx, window, 1070., 304., Left),
            "collections" => {
                click(&mut cx, window, 1070., 304., Left);
                key(&mut cx, window, "escape");
                click(&mut cx, window, 1160., 145., Left);
            }
            "sort" => {
                key(&mut cx, window, "escape");
                click(&mut cx, window, 1340., 145., Left);
            }
            "context" => {
                click(&mut cx, window, 1340., 145., Left);
                click(&mut cx, window, 1203., 887., Left);
                click(&mut cx, window, 1201., 289., Right);
            }
            "context-copy" => move_mouse(&mut cx, window, 1270., 355.),
            "context-open" => move_mouse(&mut cx, window, 1270., 387.),
            _ => {}
        }
        move_mouse(&mut cx, window, 10., 10.);
        window.update(&mut cx, |s, w, cx| {
            assert_eq!(s.order.len(), 4, "{:?}", s.load_error);
            assert_eq!(s.song().unwrap().title, "Azure Orbit");
            match *name {
                "settings" => s.prefs.settings_open = true,
                "visualizer" => s.settings_visualizer = true,
                "tags" => assert_eq!(s.popup, Some(Popup::Tags)),
                "tags-selected" => assert_eq!(s.query.tags, ["fixture"]),
                "collections" => assert_eq!(s.popup, Some(Popup::Collections)),
                "sort" => assert_eq!(s.popup, Some(Popup::Sort)),
                "context" => assert_eq!(s.popup, Some(Popup::Song(s.order[1]))),
                "context-copy" => assert_eq!(s.submenu, Some(Submenu::Copy)),
                "context-open" => assert_eq!(s.submenu, Some(Submenu::Open)),
                "shortcuts" => s.show_popup(Popup::Shortcuts, w, cx),
                "debug" => {
                    s.popup = None;
                    s.prefs.debug = true;
                    s.load_debug(cx);
                }
                "small" => {
                    s.prefs.debug = false;
                    w.resize(size(px(390.), px(730.)));
                }
                _ => {}
            }
            cx.notify();
        })?;
        if *name == "small" {
            cx.simulate_window_scale_factor_change(window.into(), 1.);
        }
        for frame in 0..3 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            if i == 0 && frame == 0 {
                eprintln!(
                    "Offscreen GPUI startup through first library draw: {:.2?}",
                    start_app.elapsed()
                );
            }
        }
        if i == 0 {
            let start = std::time::Instant::now();
            while !window.update(&mut cx, |s, _, _| s.video.is_some())? {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(5),
                    "Muted video preview never arrived"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
                cx.run_until_parked();
            }
            cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        }
        if i == 0 {
            eprintln!(
                "Offscreen GPUI startup through first video frame: {:.2?}",
                start_app.elapsed()
            );
        }
        let shot = cx.capture_screenshot(window.into())?;
        #[cfg(target_os = "linux")]
        if i == 0
            && let Ok(rollup) = std::fs::read_to_string("/proc/self/smaps_rollup")
            && let Some(value) = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))
            && let Some(kib) = value
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        {
            eprintln!(
                "GPUI offscreen player test process PSS: {:.1} MiB",
                kib / 1024.
            );
        }
        let size = shot.size();
        let mut bytes = shot.into_bytes();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let dimensions = (size.width.0 as u32, size.height.0 as u32);
        assert_eq!(
            dimensions,
            if *name == "small" {
                (390, 730)
            } else {
                (1440, 920)
            }
        );
        image::save_buffer(
            format!("test-results/{name}-native.png"),
            &bytes,
            dimensions.0,
            dimensions.1,
            image::ColorType::Rgba8,
        )?;
        if std::env::var_os("OMP_COMPARE_REFERENCE").is_some() {
            let reference = image::open(format!("test-results/{name}-reference.png"))?.into_rgba8();
            assert_eq!(reference.dimensions(), dimensions);
            let mut changed = 0;
            let mut delta = 0u64;
            for (a, b) in bytes.as_chunks::<4>().0.iter().zip(reference.pixels()) {
                let rgb = [0, 1, 2].map(|i| a[i].abs_diff(b[i]));
                if rgb.iter().any(|v| *v > 16) {
                    changed += 1;
                }
                delta += rgb.into_iter().map(u64::from).sum::<u64>();
            }
            let pixels = f64::from(dimensions.0 * dimensions.1);
            eprintln!(
                "{name}: mean absolute channel error {:.2}/255, {:.2}% of pixels differ by >16",
                delta as f64 / (pixels * 3.),
                100. * changed as f64 / pixels
            );
        }
    }
    window.update(&mut cx, |s, _, cx| {
        s.prefs.caption = false;
        s.prefs.videos = false;
        s.update_video(cx);
        s.toggle(cx);
    })?;
    let wait = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        if window.update(&mut cx, |s, _, _| {
            s.video.is_none() && s.waveform.iter().any(|sample| sample.abs() > 0.01)
        })? {
            break;
        }
        assert!(
            wait.elapsed().as_secs() < 5,
            "No audio signal from muted libmpv playback"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Use a color absent from the blue fixture to check actual painted output.
    for (style, _) in super::settings::choices("Visualizer style") {
        window.update(&mut cx, |s, _, cx| {
            let v = &mut s.prefs.visualizer;
            v.style = (*style).into();
            v.color_mode = "custom".into();
            v.color1 = "#00ff00".into();
            v.color2 = "#00ff00".into();
            v.line_position = "middle-horizontal".into();
            v.opacity = 100.;
            v.max_fps = 0;
            v.mode = "waveform".into();
            cx.notify();
        })?;
        draw(&mut cx, window);
        let pixels = cx.capture_screenshot(window.into())?.into_bytes();
        let green = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .take(390 * 250)
            .filter(|pixel| pixel[1] > 160 && pixel[0] < 100 && pixel[2] < 100)
            .count();
        assert!(
            green > 10,
            "{style} did not paint onto the stage ({green} green pixels)"
        );
    }
    Ok(())
}

use gpui::{
    Focusable, HeadlessAppContext as Headless, InputEvent, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, WindowHandle,
};

fn draw(cx: &mut Headless, win: WindowHandle<Music>) {
    cx.run_until_parked();
    cx.update_window(win.into(), |_, w, cx| w.draw(cx).clear(cx))
        .unwrap();
}
fn dispatch(cx: &mut Headless, win: WindowHandle<Music>, event: impl InputEvent) {
    cx.update_window(win.into(), |_, w, cx| {
        w.dispatch_event(event.to_platform_input(), cx);
    })
    .unwrap();
    draw(cx, win);
}
fn move_mouse(cx: &mut Headless, win: WindowHandle<Music>, x: f32, y: f32) {
    dispatch(
        cx,
        win,
        MouseMoveEvent {
            position: point(px(x), px(y)),
            ..Default::default()
        },
    );
}
fn click(cx: &mut Headless, win: WindowHandle<Music>, x: f32, y: f32, button: MouseButton) {
    let position = point(px(x), px(y));
    move_mouse(cx, win, x, y);
    dispatch(
        cx,
        win,
        MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    dispatch(
        cx,
        win,
        MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
}
fn key(cx: &mut Headless, win: WindowHandle<Music>, key: &'static str) {
    dispatch(
        cx,
        win,
        KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
    );
}

fn drag_caption(
    cx: &mut Headless,
    win: WindowHandle<Music>,
) -> anyhow::Result<gpui::Point<gpui::Pixels>> {
    use MouseButton::Left;
    dispatch(
        cx,
        win,
        MouseDownEvent {
            position: point(px(100.), px(40.)),
            button: Left,
            click_count: 1,
            ..Default::default()
        },
    );
    let destination = point(px(920.), px(410.));
    dispatch(
        cx,
        win,
        MouseMoveEvent {
            position: destination,
            pressed_button: Some(Left),
            ..Default::default()
        },
    );
    win.update(cx, |s, _, _| {
        assert!(matches!(
            s.drag,
            Some(super::Drag::Caption {
                offset: Some(_),
                ..
            })
        ));
        assert_eq!(s.prefs.caption_position, "top-left");
    })?;
    let dragged = win.update(cx, |s, _, _| s.motion.caption.bounds.get().origin)?;
    dispatch(
        cx,
        win,
        MouseUpEvent {
            position: destination,
            button: Left,
            click_count: 1,
            ..Default::default()
        },
    );
    win.update(cx, |s, _, _| {
        assert_eq!(s.prefs.caption_position, "right-center")
    })?;
    Ok(dragged)
}

#[test]
#[ignore = "requires the synthetic library"]
fn interact_with_player() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let mut startup = super::Startup::prepare(Options {
        library: Some(std::path::absolute("tests/environment").unwrap()),
        cache: Some(directory.path().into()),
        headless: true,
        mute: true,
    });
    // Exercise input handling without a playback clock advancing between clicks.
    startup.playback = None;
    let mut cx = Headless::with_asset_source(
        gpui_platform::current_text_system(),
        Arc::new(crate::Assets),
    );
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let win = cx.open_window(size(px(1440.), px(920.)), |w, cx| {
        cx.new(|cx| Music::new(w, cx, startup))
    })?;
    cx.simulate_window_scale_factor_change(win.into(), 1.);
    wait_for_library(&mut cx, win);
    draw(&mut cx, win);
    draw(&mut cx, win);
    use MouseButton::{Left, Right};
    // A click at the opposite end of the full-width caption does not relocate it.
    click(&mut cx, win, 730., 36., Left);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.prefs.caption_position, "top-left")
    })?;
    drag_caption(&mut cx, win)?;
    click(&mut cx, win, 1038., 145., Left);
    let tag_origin = win.update(&mut cx, |s, _, _| {
        assert_eq!(s.popup, Some(Popup::Tags));
        assert!(s.query.tag_all);
        assert_eq!(s.filter_cursor, 0);
        s.anchor.get().bottom_left()
    })?;
    // Option clicks and changing the width of the trigger must leave the menu in place.
    click(&mut cx, win, 1169., 229., Left);
    click(&mut cx, win, 1070., 304., Left);
    click(&mut cx, win, 1070., 336., Left);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.query.tags, ["fixture", "azure"]);
        assert!(!s.query.tag_all);
        assert_eq!(s.popup, Some(Popup::Tags));
        assert_eq!(s.anchor.get().bottom_left(), tag_origin);
    })?;
    click(&mut cx, win, 1210., 229., Left);
    click(&mut cx, win, 1070., 267., Left);
    win.update(&mut cx, |s, _, _| {
        assert!(s.query.tags.is_empty());
        assert!(s.query.tag_all);
        assert_eq!(s.anchor.get().bottom_left(), tag_origin);
    })?;
    key(&mut cx, win, "down");
    key(&mut cx, win, "enter");
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.query.tags, ["fixture"]);
        assert_eq!(s.order.len(), 4);
    })?;
    key(&mut cx, win, "up");
    key(&mut cx, win, "enter");
    key(&mut cx, win, "escape");
    win.update(&mut cx, |s, _, _| assert!(s.query.tags.is_empty()))?;
    click(&mut cx, win, 1340., 145., Left);
    key(&mut cx, win, "up");
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.popup, Some(Popup::Sort));
        assert_eq!(s.filter_cursor, 0);
    })?;
    key(&mut cx, win, "end");
    key(&mut cx, win, "down");
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.filter_cursor, super::SORTS.len() - 1);
        assert_eq!(s.prefs.sort, "title");
    })?;
    key(&mut cx, win, "escape");
    click(&mut cx, win, 1375., 289., Left);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.prefs.favorites.len(), 1);
        assert!(!s.playing);
        assert_eq!(s.song().unwrap().title, "Azure Orbit");
    })?;
    click(&mut cx, win, 1160., 91., Left);
    win.update(&mut cx, |s, _, _| assert_eq!(s.order.len(), 1))?;
    click(&mut cx, win, 1120., 240., Left);
    win.update(&mut cx, |s, _, _| {
        assert!(s.playing);
        assert_eq!(s.song().unwrap().title, "Coral Circuit");
    })?;
    key(&mut cx, win, "space");
    win.update(&mut cx, |s, _, _| assert!(!s.playing))?;
    click(&mut cx, win, 1048., 91., Left);
    click(&mut cx, win, 1160., 366., Right);
    win.update(&mut cx, |s, _, _| {
        assert!(matches!(s.popup, Some(Popup::Song(_))))
    })?;
    click(&mut cx, win, 1000., 335., Right);
    win.update(&mut cx, |s, _, _| assert_eq!(s.popup, None))?;
    click(&mut cx, win, 1160., 366., Right);
    for (x, y, submenu) in [
        (1220., 432., Some(Submenu::Copy)),
        (1000., 430., Some(Submenu::Copy)),
        (1220., 464., Some(Submenu::Open)),
        (1220., 390., None),
    ] {
        move_mouse(&mut cx, win, x, y);
        win.update(&mut cx, |s, _, _| {
            assert_eq!(s.submenu, submenu);
            assert_eq!(s.anchor.get().origin, point(px(1160.), px(366.)));
        })?;
    }
    key(&mut cx, win, "enter");
    win.update(&mut cx, |s, _, _| assert_eq!(s.queue.pending.len(), 1))?;
    click(&mut cx, win, 760., 885., Left);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.song().unwrap().title, "Emerald Current")
    })?;
    click(&mut cx, win, 720., 849., Left);
    win.update(&mut cx, |s, _, _| {
        assert!((s.position - s.duration * 0.5).abs() < 0.05)
    })?;
    click(&mut cx, win, 1203., 887., Left);
    win.update(&mut cx, |s, _, _| assert!(s.prefs.settings_open))?;
    click(&mut cx, win, 140., 94., Left);
    win.update(&mut cx, |s, _, _| assert!(s.settings_visualizer))?;
    key(&mut cx, win, "escape");
    win.update(&mut cx, |s, w, cx| {
        s.show_popup(Popup::Color(1), w, cx);
        s.adjust_color(1, 2, 0.);
    })?;
    draw(&mut cx, win);
    key(&mut cx, win, "escape");
    win.update(&mut cx, |s, w, cx| {
        assert_eq!(s.prefs.visualizer.color2, "#aa88ff");
        s.show_popup(Popup::Color(1), w, cx);
        s.adjust_color(1, 2, 0.);
    })?;
    draw(&mut cx, win);
    key(&mut cx, win, "enter");
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.prefs.visualizer.color2, "#000000")
    })?;
    // Both settings tabs scroll far enough to show their last row.
    for tab in [0, 1] {
        win.update(&mut cx, |s, _, cx| {
            s.prefs.settings_open = true;
            s.settings_visualizer = tab == 1;
            cx.notify();
        })?;
        draw(&mut cx, win);
        draw(&mut cx, win);
        win.update(&mut cx, |s, _, _| {
            let scroll = &s.settings_scroll[tab];
            let content = scroll.bounds_for_item(0).unwrap();
            assert!(scroll.max_offset().y > px(0.));
            assert!(content.bottom() - scroll.max_offset().y <= scroll.bounds().bottom());
        })?;
    }
    // Queue rows span the popover, which keeps their remove buttons at its right edge.
    win.update(&mut cx, |s, w, cx| {
        s.prefs.settings_open = false;
        s.queue.pending.extend([0, 1]);
        s.show_popup(Popup::Queue, w, cx);
    })?;
    draw(&mut cx, win);
    click(&mut cx, win, 1396., 746., Left);
    win.update(&mut cx, |s, _, _| assert_eq!(s.queue.pending, [1]))?;
    key(&mut cx, win, "escape");
    win.update(&mut cx, |s, _, _| s.queue.pending.clear())?;
    key(&mut cx, win, "ctrl-f");
    draw(&mut cx, win);
    win.update(&mut cx, |s, w, cx| {
        assert!(!s.prefs.settings_open);
        assert!(s.search.focus_handle(cx).is_focused(w));
        s.search.update(cx, |input, cx| {
            input.content = "Azure".into();
            cx.notify();
        });
    })?;
    cx.run_until_parked();
    cx.advance_clock(std::time::Duration::from_millis(200));
    draw(&mut cx, win);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.order.len(), 1);
        assert_eq!(s.songs[s.order[0]].title, "Azure Orbit");
        assert_eq!(s.song().unwrap().title, "Emerald Current");
    })?;
    // Exercise a long, virtualized tag list and a trigger that truncates beside Date added.
    win.update(&mut cx, |s, _, cx| {
        s.prefs.sort = "dateAdded".into();
        s.tags = (0..40_423)
            .map(|i| (format!("a very long tag name {i}"), 4_864))
            .collect();
        cx.notify();
    })?;
    draw(&mut cx, win);
    click(&mut cx, win, 1038., 145., Left);
    key(&mut cx, win, "pagedown");
    key(&mut cx, win, "pagedown");
    key(&mut cx, win, "enter");
    win.update(&mut cx, |s, w, _| {
        assert_eq!(s.query.tags, ["a very long tag name 15"]);
        assert_eq!(s.anchor.get().bottom_left(), tag_origin);
        w.resize(size(px(1320.), px(920.)));
    })?;
    cx.simulate_window_scale_factor_change(win.into(), 1.);
    draw(&mut cx, win);
    draw(&mut cx, win);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(
            s.anchor.get().bottom_left(),
            tag_origin - point(px(120.), px(0.))
        );
    })?;
    click(&mut cx, win, 950., 267., Left);
    win.update(&mut cx, |s, _, _| assert!(s.query.tags.is_empty()))?;
    Ok(())
}

#[test]
fn slider_input_follows_thumb_centers_at_every_zoom() {
    for diameter in [6., 8., 16.] {
        for zoom in [0.75, 1., 1.25, 2.] {
            let bounds = gpui::Bounds::new(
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
fn control_feedback_and_panel_motion() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let mut startup = super::Startup::prepare(Options {
        library: Some(std::path::absolute("tests/environment")?),
        cache: Some(directory.path().into()),
        headless: true,
        mute: true,
    });
    startup.playback = None;
    let mut cx = Headless::with_platform(
        gpui_platform::current_text_system(),
        Arc::new(crate::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let win = cx.open_window(size(px(1440.), px(920.)), |w, cx| {
        cx.new(|cx| Music::new(w, cx, startup))
    })?;
    cx.simulate_window_scale_factor_change(win.into(), 1.);
    wait_for_library(&mut cx, win);
    win.update(&mut cx, |s, _, cx| {
        s.prefs.dynamic = false;
        cx.notify();
    })?;
    let advance = |cx: &mut Headless, ms| {
        cx.advance_clock(std::time::Duration::from_millis(ms));
        draw(cx, win);
    };
    let rgb = |pixels: &[u8], x: usize, y: usize| [2, 1, 0].map(|i| pixels[4 * (y * 1440 + x) + i]);
    // Sample the colored area to the left of the white play glyph.
    let play = |cx: &mut Headless| {
        let shot = cx.capture_screenshot(win.into()).unwrap();
        rgb(&shot.into_bytes(), 708, 887)
    };
    draw(&mut cx, win);
    advance(&mut cx, 300);
    let normal = play(&mut cx);
    assert_eq!(normal, [255, 102, 170]);
    move_mouse(&mut cx, win, 720., 887.);
    advance(&mut cx, 50);
    let during = play(&mut cx);
    advance(&mut cx, 150);
    let hover = play(&mut cx);
    assert_eq!(hover, [255, 133, 187]);
    assert!(normal[1] < during[1] && during[1] < hover[1], "{during:?}");
    move_mouse(&mut cx, win, 800., 500.);
    advance(&mut cx, 200);
    assert_eq!(play(&mut cx), normal);

    // An already focused field must pick up a theme change without reopening it.
    click(&mut cx, win, 1038., 145., MouseButton::Left);
    advance(&mut cx, 200);
    let caret = |cx: &mut Headless| {
        let shot = cx.capture_screenshot(win.into()).unwrap().into_bytes();
        rgb(&shot, 1039, 181)
    };
    assert_eq!(caret(&mut cx), [255, 208, 229]);
    win.update(&mut cx, |s, _, cx| {
        s.prefs.dynamic = true;
        s.palette.text = gpui::rgb(0x91ceff).into();
        s.palette.selection = gpui::rgba(0x4080ffaa).into();
        cx.notify();
    })?;
    draw(&mut cx, win);
    assert_eq!(caret(&mut cx), [145, 206, 255]);
    win.update(&mut cx, |s, w, cx| {
        s.filter.update(cx, |input, cx| {
            input.content = "fixture".into();
            input.focus(w, cx);
        });
    })?;
    draw(&mut cx, win);
    let [red, _, blue] = caret(&mut cx);
    assert!(blue > red + 80);
    key(&mut cx, win, "escape");
    win.update(&mut cx, |s, _, cx| {
        s.prefs.dynamic = false;
        cx.notify();
    })?;
    draw(&mut cx, win);

    let dragged = drag_caption(&mut cx, win)?;
    let caption = |cx: &mut Headless| win.update(cx, |s, _, _| s.motion.caption.bounds.get());
    let released = caption(&mut cx)?.origin;
    assert_eq!(released.x, dragged.x);
    // Centering an odd-height block can round to an adjacent pixel.
    assert!((released.y - dragged.y).abs() <= px(1.));
    advance(&mut cx, 48);
    let during = caption(&mut cx)?;
    advance(&mut cx, 240);
    let settled = caption(&mut cx)?;
    assert!(settled.left() < during.left() && during.left() < dragged.x);
    assert_eq!(settled.right(), px(951.));

    win.update(&mut cx, |s, _, cx| {
        s.prefs.settings_open = true;
        s.settings_visualizer = true;
        cx.notify();
    })?;
    draw(&mut cx, win);
    advance(&mut cx, 70);
    win.update(&mut cx, |s, _, _| {
        let width = s.stage_bounds.get().size.width;
        assert!(width > px(544.) && width < px(967.), "{width:?}");
    })?;
    advance(&mut cx, 250);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.stage_bounds.get().size.width, px(544.));
    })?;

    // The thumb has a 12px colored center and a 2px border on each side.
    // Check both halves of the circle even when clicking beyond its center.
    for (x, center, bars) in [(14.5, 22, 8), (385., 378, 256)] {
        // Using the slider ends an open edit instead of leaving a stale number behind.
        click(&mut cx, win, 350., 364., MouseButton::Left);
        win.update(&mut cx, |s, _, _| assert!(s.editing.is_some()))?;
        click(&mut cx, win, x, 401., MouseButton::Left);
        move_mouse(&mut cx, win, 800., 500.);
        advance(&mut cx, 200);
        win.update(&mut cx, |s, _, _| {
            assert_eq!(s.prefs.visualizer.bar_count, bars);
            assert!(s.editing.is_none());
        })?;
        let shot = cx.capture_screenshot(win.into())?.into_bytes();
        for x in center - 4..=center + 4 {
            assert_eq!(rgb(&shot, x, 401), [255, 179, 213], "x = {x}");
        }
    }
    let hide = |cx: &mut Headless, hide| {
        win.update(cx, |s, _, cx| {
            s.prefs.sidebar_hidden = hide;
            s.hidden = hide;
            cx.notify();
        })
        .unwrap();
        draw(cx, win);
    };
    let stage = |cx: &mut Headless| win.update(cx, |s, _, _| s.stage_bounds.get().size);
    let open = stage(&mut cx)?;
    hide(&mut cx, true);
    advance(&mut cx, 80);
    let closing = stage(&mut cx)?;
    assert!(closing.width > open.width && closing.height > open.height);
    hide(&mut cx, false);
    assert_eq!(stage(&mut cx)?, closing);
    advance(&mut cx, 300);
    assert_eq!(stage(&mut cx)?, open);

    cx.update(|cx| cx.set_reduce_motion(true));
    win.update(&mut cx, |s, _, cx| {
        s.prefs.settings_open = false;
        cx.notify();
    })?;
    draw(&mut cx, win);
    win.update(&mut cx, |s, _, _| {
        assert_eq!(s.stage_bounds.get().size.width, px(967.));
    })?;
    check_transport_alignment(&mut cx, win)?;
    Ok(())
}

fn check_transport_alignment(cx: &mut Headless, win: WindowHandle<Music>) -> anyhow::Result<()> {
    for width in [1440usize, 851, 761, 600, 521, 390] {
        win.update(cx, |s, w, cx| {
            s.prefs.dynamic = false;
            s.prefs.controls_left = false;
            w.resize(size(px(width as f32), px(730.)));
            cx.notify();
        })?;
        cx.simulate_window_scale_factor_change(win.into(), 1.);
        draw(cx, win);
        draw(cx, win);
        let height = win.update(cx, |s, _, _| s.transport_height() as usize)?;
        let pixels = cx.capture_screenshot(win.into())?.into_bytes();
        let x = width / 2;
        let y = 730 - height / 2;
        // Measure visible glyphs, since symmetric hit targets can hide biased icon padding.
        let bright = |x, y| pixels[4 * (y * width + x) + 2] > 120;
        let middle = |range: std::ops::Range<usize>, lit: &dyn Fn(usize) -> bool| {
            let mut span = range.filter(|&i| lit(i));
            (span.next().unwrap() + span.next_back().unwrap() + 1) as f32 / 2.
        };
        let play_x = middle(x - 21..x + 21, &|i| bright(i, y));
        let play_y = middle(y - 24..y + 24, &|i| bright(x, i));
        let limit = if width <= 760 { 46 } else { 60 };
        let previous = middle(x - limit..x - 21, &|i| bright(i, y));
        let next = middle(x + 21..x + limit, &|i| bright(i, y));
        assert!(
            (play_x - width as f32 / 2.).abs() <= 1.,
            "width {width}, play x {play_x}"
        );
        assert!(
            (play_y - y as f32).abs() <= 1.,
            "width {width}, play y {play_y}"
        );
        assert!(
            (previous + next - 2. * play_x).abs() <= 2.,
            "width {width}, previous {previous}, play {play_x}, next {next}"
        );
    }
    Ok(())
}

fn wait_for_library(cx: &mut Headless, win: WindowHandle<Music>) {
    let start = std::time::Instant::now();
    while win.update(cx, |s, _, _| s.loading).unwrap() {
        assert!(start.elapsed().as_secs() < 10, "Import took too long");
        std::thread::sleep(std::time::Duration::from_millis(1));
        cx.run_until_parked();
    }
}
