mod controls;
#[cfg(test)]
mod gallery;
mod glass;
mod import;
mod interaction;
mod layout;
mod list;
mod maps;
mod menus;
mod motion;
mod playback;
mod scroll;
mod settings;
mod stage;
mod style;
#[cfg(test)]
mod tests;
mod transport;

pub use import::Startup;

use crate::{
    Options,
    artwork::{self, Picture, Theme, theme},
    engine::{self, Command, Engine},
    input::TextInput,
    library,
    model::{Song, media_path},
    prefs::{self, Preferences, Repeat, Sort},
    query::{self, Query},
    queue::Queue,
    services::Services,
    visualizer::{self, Chart, Visualizer},
};
use controls::*;
use glass::Surface;
use gpui::{prelude::*, *};
use motion::{Control, animate, mix};
use scroll::ScrollTarget;
use std::{
    cell::Cell,
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use style::*;

type Cx<'a> = Context<'a, Music>;
type Rows = Vec<(String, usize)>;

#[derive(PartialEq, Clone, Copy, Debug)]
enum Popup {
    Tags,
    Collections,
    Sort,
    Queue,
    Shortcuts,
    Cache,
    Reset,
    Song(usize),
    Picker(&'static str),
    Color(usize),
}

#[derive(Clone, Copy)]
enum Drag {
    Scrollbar(ScrollTarget, Pixels),
    List,
    Settings,
    Maps(Bounds<Pixels>),
    Caption {
        start: Point<Pixels>,
        offset: Option<Point<Pixels>>,
    },
    Seek,
    Volume(Bounds<Pixels>),
    Value(Bounds<Pixels>, settings::RangeControl),
    Color(Bounds<Pixels>, usize, usize),
}

pub struct Music {
    focus: FocusHandle,
    search: Entity<TextInput>,
    facets: menus::Facets,
    panel: settings::Panel,
    shortcuts_scroll: ScrollHandle,
    cache_bytes: u64,
    scroll: UniformListScrollHandle,
    maps: maps::Maps,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    popup: Option<Popup>,
    submenu: Option<menus::Submenu>,
    /// The highlighted option of the open popup.
    cursor: usize,
    drag: Option<Drag>,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    viewport: Size<Pixels>,
    fullscreen: bool,
    /// The zoom level the user chose, and the part of it that fits the window.
    zoom_level: f32,
    zoom: f32,
    zoom_until: Option<Instant>,
    auto_hide: bool,
    activity: Instant,
    hidden: bool,
    motion: motion::Layout,
    prefs: Preferences,
    config: Option<PathBuf>,
    cache: PathBuf,
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    loading: bool,
    load_error: Option<String>,
    songs: Arc<Vec<Arc<Song>>>,
    tags: Rows,
    collections: Rows,
    beatmaps: usize,
    query: Query,
    query_task: Option<Task<()>>,
    order: Arc<Vec<usize>>,
    selected: Option<usize>,
    current: Option<usize>,
    queue: Queue,
    generation: u64,
    engine: Option<Engine>,
    services: Option<Services>,
    last_sync: Instant,
    started: bool,
    playing: bool,
    position: f64,
    duration: f64,
    preview: Option<f32>,
    error: Option<String>,
    video: Option<Picture>,
    hero: Option<Picture>,
    hero_task: Option<Task<()>>,
    thumbs: list::Thumbs,
    palette: Theme,
    visualizer: Visualizer,
    sound: engine::Sound,
    /// What the visualizer knows about the current song, and the map file that says so.
    chart: Chart,
    chart_file: Option<String>,
    chart_task: Option<Task<()>>,
    debug: stage::DebugPanel,
    save_task: Option<Task<()>>,
    view: Option<engine::View>,
}

impl Drop for Music {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(file) = &self.config {
            let _ = self.prefs.save(file);
        }
    }
}

impl Music {
    // Window close can release Music before app quit, or app quit can close
    // the window. Start both joins on release and let GPUI's bounded quit
    // phase wait for them in either order.
    fn install_media_shutdown(cx: &Cx) {
        let (pending, finished) = async_channel::bounded::<()>(1);
        cx.on_release(move |app, cx| {
            if let Some(engine) = app.engine.take() {
                let pending = pending.clone();
                cx.background_spawn(async move {
                    drop(engine);
                    drop(pending);
                })
                .detach();
            }
            // MPRIS joins a D-Bus thread. Windows and macOS controls stay
            // on the UI thread that created them.
            #[cfg(target_os = "linux")]
            if let Some(services) = app.services.take() {
                cx.background_spawn(async move {
                    drop(services);
                    drop(pending);
                })
                .detach();
            }
        })
        .detach();
        App::on_app_quit(cx, move |_| {
            let finished = finished.clone();
            async move {
                let _ = finished.recv().await;
            }
        })
        .detach();
    }

    pub fn new(window: &mut Window, cx: &mut Cx, startup: Startup) -> Self {
        let Startup {
            config,
            prefs,
            root,
            cache,
            headless,
            import,
            playback,
        } = startup;
        let isolated = config.is_none();
        Self::install_media_shutdown(cx);
        let query = Query {
            tag_all: true,
            sort: prefs.sort,
            descending: prefs.descending,
            ..Default::default()
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search = cx.new(|cx| TextInput::new("Search songs", cx));
        let facets = menus::Facets::new(cx);
        let panel = settings::Panel::new(window, cx);
        cx.observe(&search, |this, input, cx| {
            let text = input.read(cx).content.to_string();
            if this.query.search != text {
                this.query.search = text;
                this.requery(true, cx);
            }
            cx.notify();
        })
        .detach();
        let services = if isolated {
            None
        } else {
            let (tx, rx) = async_channel::bounded(32);
            cx.spawn(async move |this, cx| {
                while let Ok(event) = rx.recv().await {
                    if this.update(cx, |this, cx| this.media(event, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            #[cfg(target_os = "windows")]
            let hwnd = {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                window.window_handle().ok().and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut _),
                    _ => None,
                })
            };
            #[cfg(not(target_os = "windows"))]
            let hwnd = None;
            Some(Services::new(hwnd, tx))
        };
        let engine = playback.map(|(engine, rx)| {
            cx.spawn(async move |this, cx| {
                while let Ok(update) = rx.recv().await {
                    if this
                        .update(cx, |this, cx| this.update_playback(update, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            engine
        });
        let mut app = Self {
            focus,
            search,
            facets,
            panel,
            shortcuts_scroll: Default::default(),
            cache_bytes: 0,
            scroll: Default::default(),
            maps: Default::default(),
            anchor: Default::default(),
            popup: None,
            submenu: None,
            cursor: 0,
            drag: None,
            stage_bounds: Default::default(),
            viewport: window.viewport_size(),
            fullscreen: false,
            zoom_level: 1.,
            zoom: 1.,
            zoom_until: None,
            auto_hide: false,
            activity: Instant::now(),
            hidden: false,
            motion: Default::default(),
            prefs,
            config,
            cache,
            root,
            cancel: Default::default(),
            progress: Default::default(),
            loading: false,
            load_error: None,
            songs: Default::default(),
            tags: vec![],
            collections: vec![],
            beatmaps: 0,
            query,
            query_task: None,
            order: Default::default(),
            selected: None,
            current: None,
            queue: Default::default(),
            generation: 0,
            engine,
            services,
            last_sync: Instant::now(),
            started: false,
            playing: false,
            position: 0.,
            duration: 0.,
            preview: None,
            error: None,
            video: None,
            hero: None,
            hero_task: None,
            thumbs: Default::default(),
            palette: Theme::default(),
            visualizer: Default::default(),
            sound: Default::default(),
            chart: Default::default(),
            chart_file: None,
            chart_task: None,
            debug: Default::default(),
            save_task: None,
            view: None,
        };
        app.apply_volume();
        app.begin_import(import, cx);
        if !headless {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    if this
                        .update(cx, |this, cx| {
                            let hide = this.auto_hide
                                && this.activity.elapsed() >= Duration::from_secs(1)
                                && this.drag.is_none()
                                && this.popup.is_none();
                            let clear_zoom = this.zoom_until.is_some_and(|t| Instant::now() > t);
                            if clear_zoom {
                                this.zoom_until = None;
                            }
                            if hide != this.hidden || clear_zoom || this.loading {
                                this.hidden = hide;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        app
    }

    fn theme(&self) -> Theme {
        if self.prefs.dynamic {
            self.palette
        } else {
            Theme::default()
        }
    }
    fn song(&self) -> Option<&Song> {
        self.current
            .and_then(|i| self.songs.get(i))
            .map(AsRef::as_ref)
    }
    fn changed(&mut self, cx: &mut Cx) {
        cx.notify();
        if self.config.is_some() {
            self.save_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
                let _ = this.update(cx, |this, _| {
                    if let Some(path) = &this.config
                        && let Err(e) = this.prefs.save(path)
                    {
                        eprintln!("Cannot save preferences: {e}");
                    }
                });
            }));
        }
    }
    /// Applies a change to the preferences, then refreshes whatever depends on it.
    fn set(&mut self, cx: &mut Cx, change: impl FnOnce(&mut Preferences)) {
        let art = self.prefs.background_blur();
        let (videos, storyboards) = (self.prefs.videos, self.prefs.storyboards);
        let debug = self.prefs.debug;
        change(&mut self.prefs);
        if self.prefs.background_blur() != art {
            self.reload_art(cx);
        }
        if self.prefs.videos != videos {
            self.update_video(cx);
        }
        if self.prefs.storyboards != storyboards {
            self.update_storyboard();
        }
        if self.prefs.debug != debug {
            self.load_debug(cx);
        }
        self.sync_services();
        self.changed(cx);
    }
    fn requery(&mut self, debounce: bool, cx: &mut Cx) {
        self.query.sort = self.prefs.sort;
        self.query.descending = self.prefs.descending;
        if self.query.favorites.is_some() {
            self.query.favorites = Some(self.prefs.favorites.clone());
        }
        let options = self.query.clone();
        let songs = self.songs.clone();
        self.query_task = Some(cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let order = cx
                .background_executor()
                .spawn(async move { query::query(&songs, &options) })
                .await;
            let _ = this.update(cx, |this, cx| this.install_order(order, false, cx));
        }));
        cx.notify();
    }
    fn install_order(&mut self, order: Vec<usize>, importing: bool, cx: &mut Cx) {
        let initial = !self.loading && self.current.is_none();
        let continued = importing && !self.order.is_empty();
        let order = Arc::new(order);
        if continued {
            self.queue.grow(&self.order, &order);
        }
        self.order = order;
        if initial && !self.order.is_empty() {
            self.current = Some(self.order[0]);
            self.duration = self.songs[self.order[0]].duration;
            self.reload_art(cx);
            self.load_debug(cx);
        }
        let location = self
            .current
            .and_then(|i| self.order.iter().position(|j| *j == i));
        self.selected = location.or_else(|| (!self.order.is_empty()).then_some(0));
        if let Some(at) = location
            && (!self.started || self.queue.is_empty())
        {
            self.queue.select(self.order.clone(), at);
            let index = self.order[at];
            if !self.started
                && self.engine.is_some()
                && self.prefs.videos
                && self.prefs.video(&self.songs[index]).is_some()
            {
                self.start(index, 0., true, cx);
            }
        }
        if (!continued || initial)
            && let Some(at) = self.selected
        {
            self.scroll
                .scroll_to_item_strict(at, ScrollStrategy::Center);
        }
        self.sync_services();
        cx.notify();
    }
    fn favorite(&mut self, index: usize, cx: &mut Cx) {
        let id = &self.songs[index].id;
        if !self.prefs.favorites.remove(id) {
            self.prefs.favorites.insert(id.clone());
        }
        if self.query.favorites.is_some() {
            self.requery(false, cx);
        }
        self.changed(cx);
    }
}
