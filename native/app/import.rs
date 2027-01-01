use super::*;
use anyhow::{Context as _, Result};

struct Index {
    root: PathBuf,
    songs: Vec<Arc<Song>>,
    partial: bool,
    tags: Rows,
    collections: Rows,
    bytes: u64,
    beatmaps: usize,
    query: Query,
    order: Vec<usize>,
}

pub(super) struct Import {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    result: async_channel::Receiver<Result<Index>>,
}

impl Import {
    fn begin(path: PathBuf, cache: PathBuf, query: Query) -> Self {
        // Keep at most one intermediate snapshot and reserve a slot for completion.
        let (tx, result) = async_channel::bounded(2);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicUsize::new(0));
        let job = Self {
            cancel: cancel.clone(),
            progress: progress.clone(),
            result,
        };
        std::thread::spawn(move || {
            let read = || -> Result<Index> {
                let root = library::resolve(&path)?;
                let build = |songs: Vec<Arc<Song>>, names: Vec<String>, partial: bool| {
                    let tags = query::tag_facets(&songs);
                    let collections = query::collection_facets(&songs, names);
                    let bytes = std::fs::metadata(library::cache_file(&cache))
                        .map(|m| m.len())
                        .unwrap_or(0);
                    let beatmaps = songs.iter().map(|s| s.difficulty_count).sum();
                    let order = query::query(&songs, &query);
                    Index {
                        root: root.clone(),
                        songs,
                        tags,
                        collections,
                        bytes,
                        beatmaps,
                        query: query.clone(),
                        order,
                        partial,
                    }
                };
                let last = Cell::new(Instant::now());
                let published = Cell::new(0);
                let data = library::load(&path, &cache, &cancel, |songs, names| {
                    progress.store(songs.len(), Ordering::Relaxed);
                    let elapsed = last.get().elapsed();
                    if tx.is_empty()
                        && !songs.is_empty()
                        && elapsed >= Duration::from_millis(100)
                        && (songs.len() >= 2 * published.get() || elapsed >= Duration::from_secs(1))
                    {
                        let batch = build(songs.to_vec(), names.to_vec(), true);
                        let _ = tx.try_send(Ok(batch));
                        last.set(Instant::now());
                        published.set(songs.len());
                    }
                })?;
                anyhow::ensure!(!cancel.load(Ordering::Relaxed), "Song list load cancelled");
                Ok(build(data.songs, data.collection_names, false))
            };
            let _ = tx.try_send(read());
        });
        job
    }
}

pub struct Startup {
    pub(super) config: Option<PathBuf>,
    pub(super) prefs: Preferences,
    pub(super) cache: PathBuf,
    pub(super) root: PathBuf,
    pub(super) headless: bool,
    pub(super) playback: Option<(Engine, async_channel::Receiver<engine::Update>)>,
    pub(super) import: Import,
}

impl Startup {
    // Start both independent workers before GPUI initializes its graphics adapter.
    pub fn prepare(options: Options) -> Self {
        let isolated = options.headless || options.library.is_some();
        let config = (!isolated).then(prefs::config_path);
        let mut prefs = config
            .as_ref()
            .map(|p| Preferences::load(p))
            .unwrap_or_default();
        if let Some(path) = options.library {
            prefs.path = Some(path);
        }
        let root = prefs.path.clone().unwrap_or_else(library::default_path);
        let cache = options.cache.unwrap_or_else(prefs::cache_path);
        let query = Query {
            tag_all: true,
            sort: prefs.sort,
            descending: prefs.descending,
            ..Default::default()
        };
        let import = Import::begin(root.clone(), cache.clone(), query);
        let playback = Some(engine::start(options.mute || options.headless));
        Self {
            config,
            prefs,
            root,
            cache,
            headless: options.headless,
            import,
            playback,
        }
    }
}

impl Music {
    pub(super) fn reload(&mut self, cx: &mut Cx) {
        let path = self
            .prefs
            .path
            .clone()
            .unwrap_or_else(library::default_path);
        self.begin_import(
            Import::begin(path, self.cache.clone(), self.query.clone()),
            cx,
        );
    }
    pub(super) fn begin_import(&mut self, import: Import, cx: &mut Cx) {
        self.cancel.store(true, Ordering::Relaxed);
        self.query_task = None;
        self.current = None;
        self.queue = Queue::default();
        self.order = Default::default();
        self.songs = Default::default();
        self.selected = None;
        self.tags.clear();
        self.collections.clear();
        self.beatmaps = 0;
        self.duration = 0.;
        self.error = None;
        self.debug.timestamps.clear();
        if self.started {
            self.stop(cx);
        }
        self.reload_art(cx);
        self.load_debug(cx);
        let Import {
            cancel,
            progress,
            result,
        } = import;
        self.cancel = cancel.clone();
        self.progress = progress;
        self.load_error = None;
        self.loading = true;
        self.popup = None;
        self.panel.color = None;
        if let Ok(index) = result.try_recv() {
            self.finish_import(index, cx);
        }
        if self.loading {
            cx.spawn(async move |this, cx| {
                loop {
                    let index = result
                        .recv()
                        .await
                        .context("Library worker stopped")
                        .and_then(|v| v);
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let more = this.update(cx, |this, cx| {
                        this.finish_import(index, cx);
                        this.loading
                    });
                    if !matches!(more, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn finish_import(&mut self, result: Result<Index>, cx: &mut Cx) {
        self.loading = result.as_ref().is_ok_and(|index| index.partial);
        let Index {
            root,
            partial: _,
            songs,
            tags,
            collections,
            bytes,
            beatmaps,
            query,
            order,
        } = match result {
            Ok(data) => data,
            Err(error) => {
                self.load_error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.query_task = None;
        self.cache_bytes = bytes;
        // Within an import, song indices are stable as new difficulties arrive.
        let restore = self
            .current
            .is_none()
            .then(|| {
                self.prefs
                    .last
                    .as_ref()
                    .and_then(|id| songs.iter().position(|song| song.id == *id))
            })
            .flatten();
        // The picked map of the current song can arrive after the song itself.
        self.change_media(cx, |s| {
            s.current = s.current.or(restore);
            s.songs = Arc::new(songs);
            s.root = root;
        });
        self.beatmaps = beatmaps;
        self.tags = tags;
        self.collections = collections;
        let songs = count(self.songs.len());
        self.search.update(cx, |input, _| {
            input.placeholder = format!("Search {songs} songs").into();
        });
        if restore.is_some() {
            self.duration = self.song().map_or(0., |s| s.duration);
        }
        if matches!(self.popup, Some(Popup::Tags | Popup::Collections)) {
            self.filter_facets(cx);
        }
        if query == self.query {
            self.install_order(order, true, cx);
        } else {
            self.requery(false, cx);
        }
        if self.loading {
            cx.notify();
        } else {
            self.changed(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Asset, Map};
    use core::prelude::v1::test;
    fn stream() -> (async_channel::Sender<Result<Index>>, Import) {
        let (tx, result) = async_channel::bounded(2);
        (
            tx,
            Import {
                cancel: Default::default(),
                progress: Default::default(),
                result,
            },
        )
    }
    fn batch(count: usize, partial: bool) -> Result<Index> {
        Ok(Index {
            root: PathBuf::new(),
            songs: (0..count)
                .map(|i| {
                    Arc::new(Song {
                        id: i.to_string(),
                        title: format!("Track {i}"),
                        audio: Asset {
                            hash: "a".repeat(64),
                            ..Default::default()
                        },
                        duration: 42.,
                        ..Default::default()
                    })
                })
                .collect(),
            partial,
            tags: vec![],
            collections: vec![],
            bytes: 0,
            beatmaps: count,
            query: Query {
                tag_all: true,
                ..Default::default()
            },
            order: (0..count).collect(),
        })
    }
    fn open(
        prefs: Preferences,
        import: Import,
    ) -> Result<(HeadlessAppContext, WindowHandle<Music>)> {
        let mut cx = HeadlessAppContext::with_asset_source(
            gpui_platform::current_text_system(),
            Arc::new(crate::Assets),
        );
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let startup = Startup {
            config: None,
            prefs,
            cache: Default::default(),
            root: Default::default(),
            headless: true,
            playback: None,
            import,
        };
        let win = cx.open_window(size(px(1440.), px(920.)), |w, cx| {
            cx.new(|cx| Music::new(w, cx, startup))
        })?;
        Ok((cx, win))
    }
    #[test]
    fn a_picked_map_that_arrives_after_its_song_brings_its_artwork_and_beats() -> Result<()> {
        let mut prefs = Preferences {
            last: Some("0".into()),
            ..Default::default()
        };
        prefs.picked_maps.insert("0".into(), "picked".into());
        let (tx, import) = stream();
        let (mut cx, win) = open(prefs, import)?;
        assert!(tx.try_send(batch(1, true)).is_ok());
        cx.run_until_parked();
        win.update(&mut cx, |s, _, cx| {
            assert_eq!(s.current, Some(0));
            assert!(s.hero_task.is_none());
            s.play(0, cx);
        })?;
        let mut last = batch(2, false)?;
        Song::edit(&mut last.songs[0]).maps = vec![Map {
            hash: "picked".into(),
            bpm: 90.,
            background: Some(Asset {
                hash: "b".repeat(64),
                ..Default::default()
            }),
            ..Default::default()
        }];
        assert!(tx.try_send(Ok(last)).is_ok());
        cx.run_until_parked();
        win.update(&mut cx, |s, _, _| {
            assert!(s.hero_task.is_some());
            assert_eq!(s.chart, Chart::tempo(90.));
        })?;
        // A song without maps does not move to the beats of the one before it.
        win.update(&mut cx, |s, _, cx| {
            s.play(1, cx);
            assert_eq!(s.chart, Chart::default());
        })?;
        Ok(())
    }
    #[test]
    fn streamed_results_are_playable_and_a_replaced_import_cannot_overwrite_them() -> Result<()> {
        let (old, import) = stream();
        let (mut cx, win) = open(Default::default(), import)?;
        let (tx, import) = stream();
        win.update(&mut cx, |s, _, cx| s.begin_import(import, cx))?;
        let _ = old.try_send(batch(9, false));
        assert!(tx.try_send(batch(2, true)).is_ok());
        cx.run_until_parked();
        win.update(&mut cx, |s, _, cx| {
            assert!(s.loading && s.current.is_none());
            assert_eq!(s.order.len(), 2);
            s.play(1, cx);
            s.seek(12.);
        })?;
        assert!(tx.try_send(batch(4, false)).is_ok());
        cx.run_until_parked();
        win.update(&mut cx, |s, _, cx| {
            assert!(!s.loading && s.playing);
            assert_eq!(s.order.len(), 4);
            assert_eq!(s.current, Some(1));
            assert_eq!(s.position, 12.);
            s.step(false, false, cx);
            assert_eq!(s.current, Some(2));
        })?;
        Ok(())
    }
}
