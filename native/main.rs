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
    App, AssetSource, Bounds, SharedString, WindowBounds, WindowOptions, prelude::*, px, size,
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
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(580.))),
                titlebar: None,
                app_id: Some("dev.osumediaplayer.app".into()),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                window.set_window_title("OsuMediaPlayer");
                cx.new(|cx| app::Music::new(window, cx, startup))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
