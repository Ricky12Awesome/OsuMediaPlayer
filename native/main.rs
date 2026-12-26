#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod artwork;
mod debug;
mod engine;
mod input;
mod library;
#[cfg(target_os = "linux")]
mod linux;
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
use std::{borrow::Cow, ffi::OsString, path::PathBuf, sync::atomic::AtomicBool, time::Instant};

const USAGE: &str = "\
osu-media-player [--library DIRECTORY] [--cache-dir DIRECTORY] [--mute] [--headless]
Headless loads the library, builds the index and exits without opening a window or audio device.";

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

impl Options {
    /// Returns `None` when the arguments ask for help.
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--headless") => options.headless = true,
                Some("--mute") => options.mute = true,
                Some(name @ "--library") => options.library = Some(directory(name, args.next())?),
                Some(name @ "--cache-dir") => options.cache = Some(directory(name, args.next())?),
                Some("--help" | "-h") => return Ok(None),
                _ => bail!("Unexpected argument {arg:?}"),
            }
        }
        Ok(Some(options))
    }
}

fn directory(option: &str, value: Option<OsString>) -> Result<PathBuf> {
    // A forgotten value must not swallow the next option or select the current directory.
    let value = value
        .filter(|value| !value.is_empty() && !value.as_encoded_bytes().starts_with(b"-"))
        .with_context(|| format!("{option} needs a directory"))?;
    Ok(std::path::absolute(value)?)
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

/// Loads the library, builds the index and reports how long both took.
fn index(options: Options) -> Result<()> {
    let start = Instant::now();
    let path = options
        .library
        .context("Supply --library DIRECTORY for headless indexing")?;
    let cache = options.cache.unwrap_or_else(prefs::cache_path);
    let model::Library {
        songs,
        collection_names,
    } = library::load(&path, &cache, &AtomicBool::new(false), |_, _| {})
        .with_context(|| format!("Could not index {}", path.display()))?;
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
    Ok(())
}

fn main() -> Result<()> {
    let Some(options) = Options::parse(std::env::args_os().skip(1))? else {
        println!("{USAGE}");
        return Ok(());
    };
    if options.headless {
        return index(options);
    }
    #[cfg(target_os = "linux")]
    linux::prepare()?;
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
            let window = cx.open_window(player_window_options(bounds), move |window, cx| {
                window.set_window_title("OsuMediaPlayer");
                cx.new(|cx| app::Music::new(window, cx, startup))
            });
            cx.spawn(async move |_| {
                // No window means nothing would ever close and quit the app.
                if let Err(error) = window.await {
                    eprintln!("Error: Could not open the player window: {error:#}");
                    std::process::exit(1);
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Options>> {
        Options::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn options_accept_directories_in_any_order() -> Result<()> {
        let options = parse(&["--cache-dir", "cache", "--mute", "--library", "/osu"])?.unwrap();
        assert!(options.mute && !options.headless);
        assert_eq!(options.library, Some(std::path::absolute("/osu")?));
        assert_eq!(options.cache, Some(std::env::current_dir()?.join("cache")));
        // The development script passes its own library before the caller's arguments.
        let options = parse(&["--library", "/first", "--library", "/second"])?.unwrap();
        assert_eq!(options.library, Some(std::path::absolute("/second")?));
        assert!(parse(&["--mute", "--help"])?.is_none());
        Ok(())
    }

    #[test]
    fn options_reject_missing_directories_and_unknown_arguments() {
        for option in ["--library", "--cache-dir"] {
            assert!(parse(&[option]).is_err());
            for value in ["", "--headless", "--mute", "--help", "-h"] {
                assert!(parse(&[option, value]).is_err(), "{option} {value:?}");
            }
        }
        for argument in ["", "--nope", "/osu", "--library=/osu"] {
            assert!(parse(&[argument]).is_err(), "{argument:?}");
        }
    }
}
