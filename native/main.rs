#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod artwork;
mod debug;
mod engine;
mod input;
mod library;
mod model;
mod player;
mod prefs;
mod query;
mod queue;
mod services;
mod visualizer;

use anyhow::{Context as _, Result, bail};
use gpui::{
    App, AssetSource, Bounds, Pixels, SharedString, WindowBounds, WindowOptions, prelude::*, px,
    size,
};
use include_dir::{Dir, include_dir};
use std::{borrow::Cow, path::PathBuf, sync::atomic::AtomicBool, time::Instant};

struct Assets;
static ICONS: Dir = include_dir!("$CARGO_MANIFEST_DIR/native/assets/icons");
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.get_file(path).map(|f| Cow::Borrowed(f.contents())))
    }
    fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .files()
            .filter_map(|f| f.path().to_str())
            .filter(|p| p.starts_with(prefix))
            .map(Into::into)
            .collect())
    }
}

fn init(cx: &mut App) {
    input::bind(cx);
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("assets/400.ttf"),
        include_bytes!("assets/600.ttf"),
        include_bytes!("assets/700.ttf"),
        include_bytes!("assets/800.ttf"),
        include_bytes!("assets/900.ttf"),
    ];
    if let Err(error) = cx
        .text_system()
        .add_fonts(fonts.into_iter().map(Cow::Borrowed).collect())
    {
        eprintln!("Could not load Nunito Sans: {error}");
    }
}

#[derive(Default)]
struct Options {
    headless: bool,
    mute: bool,
    library: Option<PathBuf>,
    cache: Option<PathBuf>,
}

fn player_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(360.), px(580.))),
        titlebar: None,
        app_id: Some("dev.osumediaplayer.app".into()),
        // Keep video and visualizer frames at playback cadence when another window has focus.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

#[cfg(target_os = "linux")]
fn gtk_cursor_theme(settings: &str) -> Option<&str> {
    settings.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let name = value.trim().trim_matches('"');
        (key.trim() == "gtk-cursor-theme-name"
            && !matches!(name, "" | "." | "..")
            && !name.contains(['/', '\0']))
        .then_some(name)
    })
}

#[cfg(target_os = "linux")]
fn fallback_cursor_theme() -> Option<String> {
    // GPUI uses the compositor where possible. Its Xcursor fallback doesn't
    // read GTK settings on desktops that omit XCURSOR_THEME.
    if std::env::var_os("XCURSOR_THEME").is_some_and(|name| !name.is_empty()) {
        return None;
    }
    let config = dirs::config_dir()?;
    for path in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
        if let Ok(settings) = std::fs::read_to_string(config.join(path))
            && let Some(name) = gtk_cursor_theme(&settings)
        {
            return Some(name.to_owned());
        }
    }
    None
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn gtk_pointer_theme_uses_the_cursor_setting() {
    let config = "[Settings]\ngtk-theme-name=Dark\ngtk-cursor-theme-name = \"Breeze Light\"\n";
    assert_eq!(gtk_cursor_theme(config), Some("Breeze Light"));
    assert_eq!(gtk_cursor_theme("gtk-cursor-theme-size=24"), None);
    assert_eq!(gtk_cursor_theme("gtk-cursor-theme-name=../theme"), None);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn configure_allocator() {
    // Large temporary artwork and video buffers otherwise raise glibc's adaptive
    // mmap threshold. Each worker can then retain several decoded images in its heap.
    let tunables = std::env::var("GLIBC_TUNABLES").unwrap_or_default();
    for (option, value, variable, tunable) in [
        (
            libc::M_MMAP_THRESHOLD,
            512 * 1024,
            "MALLOC_MMAP_THRESHOLD_",
            "glibc.malloc.mmap_threshold=",
        ),
        (
            libc::M_ARENA_MAX,
            4,
            "MALLOC_ARENA_MAX",
            "glibc.malloc.arena_max=",
        ),
    ] {
        if std::env::var_os(variable).is_none()
            && !tunables.split(':').any(|v| v.starts_with(tunable))
        {
            // SAFETY: called once before starting any GPUI or playback workers.
            unsafe { libc::mallopt(option, value) };
        }
    }
}

fn main() -> Result<()> {
    let start = Instant::now();
    let mut options = Options::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--headless") => options.headless = true,
            Some("--mute") => options.mute = true,
            Some("--library") => {
                options.library = Some(std::path::absolute(
                    args.next().context("Missing library path")?,
                )?)
            }
            Some("--cache-dir") => {
                options.cache = Some(args.next().context("Missing cache directory")?.into())
            }
            Some("--help" | "-h") => {
                println!(
                    "osu-media-player [--library DIRECTORY] [--cache-dir DIRECTORY] [--mute] [--headless]\nHeadless loads the library, builds the index and exits without opening a window or audio device."
                );
                return Ok(());
            }
            _ => bail!("Unexpected argument {arg:?}"),
        }
    }
    if options.headless {
        let path = options
            .library
            .context("Supply --library DIRECTORY for headless indexing")?;
        let cache = options.cache.unwrap_or_else(prefs::cache_path);
        let crate::model::Library {
            songs,
            collection_names,
        } = library::load(&path, &cache, &AtomicBool::new(false), |_, _| {})?;
        let indexed = start.elapsed();
        let order = query::query(
            &songs,
            &query::Query {
                sort: "title".into(),
                ..Default::default()
            },
        );
        let collections = query::collection_facets(&songs, collection_names);
        let tags = query::facets(&songs, false);
        println!(
            "{} songs, {} collections, {} tags. Library and cache {:.2?}, including sort and facets {:.2?}",
            order.len(),
            collections.len(),
            tags.len(),
            indexed,
            start.elapsed()
        );
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if let Some(theme) = fallback_cursor_theme() {
        // SAFETY: still single-threaded, before starting GPUI or any workers.
        unsafe { std::env::set_var("XCURSOR_THEME", theme) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    configure_allocator();
    let startup = app::Startup::prepare(options);
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx| {
            init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1440.), px(920.)), cx);
            cx.open_window(player_window_options(bounds), move |window, cx| {
                window.set_window_title("OsuMediaPlayer");
                cx.new(|cx| app::Music::new(window, cx, startup))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
