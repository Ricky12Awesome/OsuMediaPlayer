mod controls;
mod import;
pub use import::Startup;
mod list;
mod menus;
mod motion;
use motion::{Control, animate, mix};
mod settings;
mod stage;
mod style;
use style::{ScrollTarget, Tracked};
#[cfg(test)]
mod tests;
mod transport;

use crate::{
    Options,
    artwork::{self, Theme},
    engine::{self, Command, Engine},
    input::{InputColors, TextInput},
    library,
    model::{Song, media_path},
    prefs::{self, Preferences, SORTS},
    query::{self, Query},
    queue::Queue,
    services::{NowPlaying, Services},
    visualizer::{self, Visualizer},
};
use controls::*;
use gpui::{prelude::*, *};
use souvlaki::{MediaControlEvent as Media, SeekDirection};
use std::{
    cell::Cell,
    collections::{HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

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
    Picker(&'static str, usize),
    Color(usize),
}

#[derive(Clone, Copy)]
enum Drag {
    Scrollbar(ScrollTarget, Pixels),
    List,
    Settings,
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
    input_colors: Rc<Cell<InputColors>>,
    search: Entity<TextInput>,
    filter: Entity<TextInput>,
    editor: Entity<TextInput>,
    editing: Option<(SharedString, settings::Edit)>,
    color_draft: Option<settings::ColorDraft>,
    settings_scroll: [ScrollHandle; 2],
    shortcuts_scroll: ScrollHandle,
    cache_bytes: u64,
    transfer_notice: [Option<String>; 2],
    filter_text: String,
    filter_indices: Vec<usize>,
    filter_cursor: usize,
    filter_scroll: UniformListScrollHandle,
    scroll: UniformListScrollHandle,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    popup: Option<Popup>,
    submenu: Option<menus::Submenu>,
    settings_visualizer: bool,
    expanded: HashSet<&'static str>,
    drag: Option<Drag>,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    viewport: Size<Pixels>,
    fullscreen: bool,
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
    video: Option<Arc<RenderImage>>,
    hero: Option<Arc<RenderImage>>,
    hero_task: Option<Task<()>>,
    thumbs: VecDeque<(String, Option<Arc<RenderImage>>)>,
    pending: HashSet<String>,
    palette: Theme,
    visualizer: Visualizer,
    spectrum: Vec<f32>,
    waveform: Vec<f32>,
    debug_rows: Vec<(String, String)>,
    timestamps: Vec<String>,
    debug_task: Option<Task<()>>,
    copied: Option<String>,
    copy_timer: Option<Task<()>>,
    save_task: Option<Task<()>>,
    view: Option<(u32, u32, bool, f32, String, String, usize)>,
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
            sort: prefs.sort.clone(),
            descending: prefs.descending,
            ..Default::default()
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let input_colors = Rc::new(Cell::default());
        let search = cx
            .new(|cx| TextInput::new("Search songs or try length>=120", input_colors.clone(), cx));
        let filter = cx.new(|cx| {
            TextInput::new("Search…", input_colors.clone(), cx)
                .with_text_colors(rgb(0xe9ddec).into(), rgb(0x877291).into())
        });
        let editor = cx.new(|cx| {
            TextInput::new("", input_colors.clone(), cx)
                .with_text_colors(rgb(0xeadff0).into(), rgb(0x877291).into())
        });
        cx.on_blur(&editor.focus_handle(cx), window, |s, _, cx| {
            s.commit_edit(cx)
        })
        .detach();
        cx.observe(&search, |this, input, cx| {
            let text = input.read(cx).content.to_string();
            if this.query.search != text {
                this.query.search = text;
                this.requery(true, cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&filter, |this, input, cx| {
            if this.filter_text != input.read(cx).content.as_ref() {
                this.filter_facets(cx);
                cx.notify();
            }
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
            input_colors,
            search,
            filter,
            editor,
            editing: None,
            color_draft: None,
            settings_scroll: Default::default(),
            shortcuts_scroll: Default::default(),
            cache_bytes: 0,
            transfer_notice: Default::default(),
            filter_text: String::new(),
            filter_indices: vec![],
            filter_cursor: 0,
            filter_scroll: Default::default(),
            scroll: Default::default(),
            anchor: Default::default(),
            popup: None,
            submenu: None,
            settings_visualizer: false,
            expanded: HashSet::from(["STYLE & GEOMETRY", "AUDIO RESPONSE"]),
            drag: None,
            stage_bounds: Default::default(),
            viewport: window.viewport_size(),
            fullscreen: false,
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
            thumbs: VecDeque::new(),
            pending: HashSet::new(),
            palette: Theme::default(),
            visualizer: Default::default(),
            spectrum: vec![],
            waveform: vec![],
            debug_rows: vec![],
            timestamps: vec![],
            debug_task: None,
            copied: None,
            copy_timer: None,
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
    fn requery(&mut self, debounce: bool, cx: &mut Cx) {
        self.query.sort = self.prefs.sort.clone();
        self.query.descending = self.prefs.descending;
        if self.query.favorites.is_some() {
            self.query.favorites = Some(self.prefs.favorites.clone());
        }
        let options = self.query.clone();
        let songs = self.songs.clone();
        self.query_task = Some(cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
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
                && self.songs[index].video_hash.is_some()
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
    fn send(&self, cmd: Command) {
        if let Some(e) = &self.engine {
            e.send(cmd);
        }
    }
    fn apply_volume(&mut self) {
        let volume = if self.prefs.muted {
            0.
        } else {
            self.prefs.volume
        };
        self.send(Command::Volume(volume));
        if let Some(services) = &mut self.services {
            services.set_volume(volume);
        }
    }
    fn stop(&mut self, cx: &mut Cx) {
        self.generation += 1;
        self.send(Command::Stop);
        self.started = false;
        self.playing = false;
        self.position = 0.;
        self.clear_video(cx);
        self.spectrum.clear();
        self.waveform.clear();
        self.sync_services();
    }
    fn clear_video(&mut self, cx: &mut Cx) {
        if let Some(old) = self.video.take() {
            cx.drop_image(old, None);
        }
    }
    fn play(&mut self, at: usize, cx: &mut Cx) {
        if let Some(&index) = self.order.get(at) {
            self.queue.select(self.order.clone(), at);
            self.start(index, 0., false, cx);
        }
    }
    fn update_video(&mut self, cx: &mut Cx) {
        self.clear_video(cx);
        let Some(i) = self.current else { return };
        let song = &self.songs[i];
        let path = song
            .video_hash
            .as_deref()
            .filter(|_| self.prefs.videos)
            .and_then(|hash| media_path(&self.root, hash));
        if self.started {
            self.send(Command::Video {
                path,
                offset: song.video_offset,
            });
        } else if path.is_some() {
            self.start(i, self.position, true, cx);
        }
    }

    fn start(&mut self, index: usize, position: f64, paused: bool, cx: &mut Cx) {
        let Some(song) = self.songs.get(index) else {
            return;
        };
        let Some(audio) = media_path(&self.root, &song.audio_hash) else {
            self.error = Some("Invalid audio hash".into());
            return;
        };
        let video = song
            .video_hash
            .as_deref()
            .filter(|_| self.prefs.videos)
            .and_then(|v| media_path(&self.root, v));
        let changed = self.current != Some(index);
        self.error = None;
        self.generation += 1;
        self.current = Some(index);
        self.position = position;
        self.duration = song.duration;
        self.playing = !paused;
        self.started = true;
        self.prefs.last = Some(song.id.clone());
        self.send(Command::Load {
            generation: self.generation,
            audio,
            video,
            offset: song.video_offset,
            start: position,
            paused,
        });
        self.clear_video(cx);
        if changed {
            self.reload_art(cx);
            self.load_debug(cx);
            self.timestamps.clear();
            self.visualizer = Default::default();
        }
        self.selected = self.order.iter().position(|i| *i == index);
        if let Some(at) = self.selected {
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        self.sync_services();
        self.changed(cx);
    }
    fn toggle(&mut self, cx: &mut Cx) {
        if !self.started || (self.duration > 0. && self.position >= self.duration) {
            if let Some(i) = self.current {
                self.start(i, if self.started { 0. } else { self.position }, false, cx);
            } else {
                self.play(0, cx);
            }
        } else {
            self.playing = !self.playing;
            self.send(Command::Pause(!self.playing));
            self.sync_services();
            cx.notify();
        }
    }
    fn seek(&mut self, time: f64) {
        self.position = time.clamp(0., self.duration.max(0.));
        if self.started {
            self.send(Command::Seek(self.position));
        }
        self.sync_services();
    }
    fn step(&mut self, back: bool, ended: bool, cx: &mut Cx) {
        if back && self.position > 3. {
            self.seek(0.);
        } else if let Some(i) = self
            .queue
            .step(back, self.prefs.shuffle, &self.prefs.repeat, ended)
        {
            self.start(i, 0., false, cx);
        } else if ended {
            self.playing = false;
            self.sync_services();
        } else if back {
            self.seek(0.);
        }
        cx.notify();
    }
    fn sync_services(&mut self) {
        if let Some(services) = &mut self.services {
            let song = self.current.and_then(|i| self.songs.get(i));
            let artwork = song.and_then(|s| media_path(&self.root, s.background_hash.as_deref()?));
            services.update(
                &self.prefs,
                song.map(|song| NowPlaying {
                    song,
                    artwork: artwork.as_deref(),
                    position: self.position,
                    duration: self.duration,
                    playing: self.playing,
                }),
            );
        }
        self.last_sync = Instant::now();
    }
    fn media(&mut self, event: Media, cx: &mut Cx) {
        match event {
            Media::Next => self.step(false, false, cx),
            Media::Previous => self.step(true, false, cx),
            Media::Toggle => self.toggle(cx),
            Media::Play if !self.playing => self.toggle(cx),
            Media::Pause if self.playing => self.toggle(cx),
            Media::Stop => self.stop(cx),
            Media::SetPosition(pos) => self.seek(pos.0.as_secs_f64()),
            Media::SeekBy(dir, delta) => self.seek(
                self.position
                    + if dir == SeekDirection::Forward {
                        delta.as_secs_f64()
                    } else {
                        -delta.as_secs_f64()
                    },
            ),
            Media::Seek(dir) => self.seek(
                self.position
                    + if dir == SeekDirection::Forward {
                        10.
                    } else {
                        -10.
                    },
            ),
            Media::SetVolume(v) if v.is_finite() => {
                self.prefs.volume = v.clamp(0., 1.);
                self.prefs.muted = false;
                self.apply_volume();
                self.changed(cx);
            }
            Media::Raise => cx.activate(true),
            Media::Quit => cx.quit(),
            _ => {}
        }
        cx.notify();
    }
    fn update_playback(&mut self, update: engine::Update, cx: &mut Cx) {
        if update.generation != self.generation {
            return;
        }
        let state = update.state;
        self.position = state.position;
        if state.duration > 0. {
            self.duration = state.duration;
        }
        if let Some(error) = state.error {
            let fatal = !error.starts_with("Video ") && !error.starts_with("Audio analysis:");
            self.error = Some(error);
            if fatal && state.paused {
                self.started = false;
                self.playing = false;
                self.sync_services();
            }
        }
        if !self.prefs.videos || !update.visible {
            self.clear_video(cx);
        } else if let Some(frame) = update.frame
            && !self
                .video
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &frame))
        {
            self.clear_video(cx);
            self.video = Some(frame);
        }
        self.spectrum = update.spectrum;
        self.waveform = update.waveform;
        if state.ended {
            self.step(false, true, cx);
        }
        if self.last_sync.elapsed() >= Duration::from_secs(1) {
            self.sync_services();
        }
        cx.notify();
    }
}
