//! Renders any UI state at any window size, for looking at rather than asserting on.
//!
//! `OSU_SHOTS` names a file with one shot per line: `name WIDTHxHEIGHT [token ...]`.
//! `OSU_SHOTS_LIBRARY` and `OSU_SHOTS_OUT` default to the synthetic library and test-results.
use super::{
    Music, Options, Popup,
    tests::{draw, move_mouse, placed, press, press_right, wait_for_library},
};
use gpui::{HeadlessAppContext, SharedString, WindowHandle, prelude::*, px, size};
use std::{path::PathBuf, sync::Arc, time::Duration};

type Win = WindowHandle<Music>;

fn settle(cx: &mut HeadlessAppContext, win: Win) {
    // Thumbnails arrive a few at a time, and each batch asks for another frame.
    for _ in 0..40 {
        draw(cx, win);
        if win
            .update(cx, |s, _, _| s.thumbs.pending.is_empty())
            .unwrap()
        {
            break;
        }
    }
    draw(cx, win);
}

fn apply(cx: &mut HeadlessAppContext, win: Win, token: &str) {
    let (key, value) = token.split_once('=').unwrap_or((token, ""));
    let number = || value.parse::<f32>().unwrap();
    match key {
        "tags" | "sort" | "queue" => press(cx, win, SharedString::from(key.to_owned())),
        "collections" => press(cx, win, "collection"),
        "click" => press(cx, win, SharedString::from(value.replace('_', " "))),
        // One of several numbered controls: pick=Colors:1
        "pick" => {
            let (name, index) = value.split_once(':').unwrap();
            let name = SharedString::from(name.replace('_', " "));
            press(cx, win, (name, index.parse::<usize>().unwrap()));
        }
        "menu" => press_right(cx, win, ("song", number() as usize)),
        "hover-song" => {
            let at = placed(("song", number() as usize)).center();
            move_mouse(cx, win, at.x.into(), at.y.into());
        }
        "hover" => {
            let (x, y) = value.split_once(':').unwrap();
            move_mouse(cx, win, x.parse().unwrap(), y.parse().unwrap());
        }
        "scale" => cx.simulate_window_scale_factor_change(win.into(), number()),
        "fullscreen" => {
            win.update(cx, |_, w, _| w.toggle_fullscreen()).unwrap();
        }
        _ => win
            .update(cx, |s, w, cx| {
                match key {
                    "settings" => s.prefs.settings_open = true,
                    "visualizer" => {
                        s.prefs.settings_open = true;
                        s.panel.visualizer = true;
                    }
                    "scroll" => {
                        let handle = &s.panel.scroll[s.panel.visualizer as usize];
                        handle.set_offset(gpui::point(px(0.), px(-number())));
                    }
                    "list-scroll" => s
                        .scroll
                        .scroll_to_item_strict(number() as usize, gpui::ScrollStrategy::Top),
                    "shortcuts" => s.show_popup(Popup::Shortcuts, w, cx),
                    "reset" => s.show_popup(Popup::Reset, w, cx),
                    "cache" => s.show_popup(Popup::Cache, w, cx),
                    "copy" => s.submenu = Some(super::menus::Submenu::Copy),
                    "open" => s.submenu = Some(super::menus::Submenu::Open),
                    "queued" => {
                        let order = s.order.clone();
                        s.queue.pending = order.iter().copied().take(number() as usize).collect();
                    }
                    "favorites" => {
                        let ids = s.songs.iter().step_by(3).map(|song| song.id.clone());
                        s.prefs.favorites = ids.collect();
                    }
                    "only-favorites" => {
                        s.query.favorites = Some(Default::default());
                        s.requery(false, cx);
                    }
                    "search" => {
                        let text = value.replace('_', " ");
                        s.search.update(cx, |input, cx| {
                            input.content = text.into();
                            cx.notify();
                        });
                    }
                    "find" => s.facets.input.update(cx, |input, cx| {
                        input.content = value.to_owned().into();
                        cx.notify();
                    }),
                    "tag" => {
                        s.query.tags = value.split(',').map(str::to_owned).collect();
                        s.requery(false, cx);
                    }
                    "song" => {
                        s.play(number() as usize, cx);
                        s.playing = false;
                    }
                    "at" => s.position = s.duration * f64::from(number()),
                    "playing" => {
                        s.playing = true;
                        let bin = |i: usize| {
                            let f = i as f32;
                            (0.55 / (1. + f / 30.)) * (0.6 + 0.4 * (f * 0.37).sin().abs())
                        };
                        s.sound = super::engine::Sound {
                            time: Some(s.position),
                            spectrum: (0..1024).map(bin).collect(),
                            waveform: (0..2048)
                                .map(|i| 0.5 * (i as f32 * 0.03).sin() * (i as f32 * 0.004).cos())
                                .collect(),
                        };
                    }
                    // One visualizer setting by its saved name, such as vis=style:wire-line.
                    "vis" => {
                        let (name, value) = value.split_once(':').unwrap();
                        let value = serde_json::from_str(value).unwrap_or_else(|_| value.into());
                        let mut settings = serde_json::to_value(&s.prefs.visualizer).unwrap();
                        settings[name] = value;
                        s.prefs.visualizer = serde_json::from_value(settings).unwrap();
                    }
                    "volume" => s.prefs.volume = f64::from(number()),
                    "muted" => s.prefs.muted = true,
                    "shuffle" => s.prefs.shuffle = true,
                    "left" => s.prefs.list_left = true,
                    "controls-left" => s.prefs.controls_left = true,
                    "hide-list" => s.prefs.sidebar_hidden = true,
                    "no-caption" => s.prefs.caption = false,
                    "caption" => {
                        s.prefs.caption_position = serde_json::from_value(value.into()).unwrap()
                    }
                    "plain" => s.prefs.dynamic = false,
                    "dim" => s.prefs.dim = number(),
                    "solid" => s.prefs.see_through = false,
                    "opacity" => s.prefs.panel_opacity = number(),
                    "glass" => s.set(cx, |p| p.panel_blur = number()),
                    "debug" => {
                        s.prefs.debug = true;
                        s.load_debug(cx);
                    }
                    "zoom" => s.zoom_level = number(),
                    "preview" => s.preview = Some(number()),
                    "error" => s.error = Some(value.replace('_', " ")),
                    "load-error" => {
                        s.load_error = Some(value.replace('_', " "));
                        s.songs = Default::default();
                        s.order = Default::default();
                        s.current = None;
                        s.reload_art(cx);
                    }
                    "loading" => {
                        s.loading = true;
                        s.songs = Default::default();
                        s.order = Default::default();
                        s.current = None;
                        s.reload_art(cx);
                    }
                    "empty-queue" | "none" => {}
                    _ => panic!("unknown token {token}"),
                }
                cx.notify();
            })
            .unwrap(),
    }
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(400));
    settle(cx, win);
}

#[test]
#[ignore = "renders the shots listed in OSU_SHOTS"]
fn gallery() -> anyhow::Result<()> {
    let Ok(shots) = std::env::var("OSU_SHOTS") else {
        return Ok(());
    };
    let path = |key: &str, default: &str| {
        std::path::absolute(std::env::var(key).map_or_else(|_| default.into(), PathBuf::from))
    };
    let library = path("OSU_SHOTS_LIBRARY", "tests/environment")?;
    let out = path("OSU_SHOTS_OUT", "test-results/gallery")?;
    std::fs::create_dir_all(&out)?;
    let cache = tempfile::tempdir()?;
    for line in std::fs::read_to_string(shots)?.lines() {
        let mut words = line.split_whitespace();
        let Some(name) = words.next().filter(|name| !name.starts_with('#')) else {
            continue;
        };
        let (width, height) = words.next().unwrap().split_once('x').unwrap();
        let (width, height): (f32, f32) = (width.parse()?, height.parse()?);
        let mut startup = super::Startup::prepare(Options {
            library: Some(library.clone()),
            cache: Some(cache.path().into()),
            headless: true,
            mute: true,
        });
        startup.playback = None;
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(crate::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let win = cx.open_window(size(px(width), px(height)), |w, cx| {
            cx.new(|cx| Music::new(w, cx, startup))
        })?;
        cx.simulate_window_scale_factor_change(win.into(), 1.);
        wait_for_library(&mut cx, win);
        settle(&mut cx, win);
        for token in words {
            apply(&mut cx, win, token);
        }
        // Let the visualizer's smoothing reach its level.
        if win.update(&mut cx, |s, _, _| s.playing)? {
            for _ in 0..12 {
                cx.advance_clock(Duration::from_millis(17));
                draw(&mut cx, win);
            }
        }
        let shot = cx.capture_screenshot(win.into())?;
        let size = shot.size();
        let mut bytes = shot.into_bytes();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::save_buffer(
            out.join(format!("{name}.png")),
            &bytes,
            size.width.0 as u32,
            size.height.0 as u32,
            image::ColorType::Rgba8,
        )?;
        eprintln!("{name}");
    }
    Ok(())
}
