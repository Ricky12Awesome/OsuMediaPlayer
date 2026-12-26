use anyhow::{Context, Result, bail};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr::{self, NonNull},
    sync::{Arc, OnceLock},
};

// From libmpv's client.h and render.h, without their MPV_ prefix.
const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;
const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const END_FILE_REASON_EOF: c_int = 0;
const END_FILE_REASON_ERROR: c_int = 4;
const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const RENDER_PARAM_SW_SIZE: c_int = 17;
const RENDER_PARAM_SW_FORMAT: c_int = 18;
const RENDER_PARAM_SW_STRIDE: c_int = 19;
const RENDER_PARAM_SW_POINTER: c_int = 20;
const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct RenderParam(c_int, *mut c_void);

impl RenderParam {
    fn value<T>(kind: c_int, value: &mut T) -> Self {
        Self(kind, ptr::from_mut(value).cast())
    }

    fn string(kind: c_int, value: &CStr) -> Self {
        Self(kind, value.as_ptr().cast_mut().cast())
    }

    const END: Self = Self(0, ptr::null_mut());
}

type WakeCallback = Option<unsafe extern "C" fn(*mut c_void)>;

// libmpv calls from its own threads and prohibits any reentrant client work.
// The API and render context keep their Thread pointers alive until callbacks are removed.
unsafe extern "C" fn wake_owner(context: *mut c_void) {
    unsafe { &*context.cast::<std::thread::Thread>() }.unpark();
}

macro_rules! mpv_api {
    ($($name:ident: $ty:ty),+ $(,)?) => {
        pub(super) struct Api {
            $($name: $ty,)+
            owner: std::thread::Thread,
            library: Arc<Library>,
        }

        impl Api {
            fn bind(library: Arc<Library>) -> Result<Self> {
                unsafe {
                    Ok(Self {
                        $($name: *library.get(concat!("mpv_", stringify!($name), "\0").as_bytes())?,)+
                        owner: std::thread::current(),
                        library,
                    })
                }
            }
        }
    };
}

mpv_api! {
    client_api_version: unsafe extern "C" fn() -> libc::c_ulong,
    create: unsafe extern "C" fn() -> *mut c_void,
    initialize: unsafe extern "C" fn(*mut c_void) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut c_void),
    set_option_string: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    get_property_string: unsafe extern "C" fn(*mut c_void,*const c_char)->*mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    get_property: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int,
    command: unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int,
    set_wakeup_callback: unsafe extern "C" fn(*mut c_void, WakeCallback, *mut c_void),
    render_context_set_update_callback: unsafe extern "C" fn(*mut c_void, WakeCallback, *mut c_void),
    wait_event: unsafe extern "C" fn(*mut c_void, f64) -> *const Event,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    render_context_create: unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut RenderParam) -> c_int,
    render_context_free: unsafe extern "C" fn(*mut c_void),
    render_context_update: unsafe extern "C" fn(*mut c_void) -> u64,
    render_context_render: unsafe extern "C" fn(*mut c_void, *mut RenderParam) -> c_int,
}

impl Api {
    pub fn load() -> Result<Arc<Self>> {
        // A slow decoder can outlive GPUI's quit deadline. Keep the library
        // mapped through native exit handlers, but bind each caller's wake
        // callback to its own thread (playback and metadata probes differ).
        static LIBRARY: OnceLock<Arc<Library>> = OnceLock::new();
        if let Some(library) = LIBRARY.get() {
            return Self::bind(library.clone()).map(Arc::new);
        }
        let names: &[&str] = if cfg!(target_os = "windows") {
            &["libmpv-2.dll", "mpv-2.dll"][..]
        } else if cfg!(target_os = "macos") {
            &[
                "libmpv.2.dylib",
                "libmpv.dylib",
                "/opt/homebrew/lib/libmpv.2.dylib",
                "/usr/local/lib/libmpv.2.dylib",
            ]
        } else {
            &["libmpv.so.2"]
        };
        let mut errors = Vec::new();
        for name in names {
            match unsafe { Library::new(*name) }
                .map_err(anyhow::Error::from)
                .map(Arc::new)
                .and_then(Self::bind)
            {
                Ok(mut api) if unsafe { (api.client_api_version)() } >> 16 == 2 => {
                    // Another thread may have loaded it first.
                    api.library = LIBRARY.get_or_init(|| api.library.clone()).clone();
                    return Ok(Arc::new(api));
                }
                Ok(_) => errors.push(format!("{name}: incompatible client API")),
                Err(error) => errors.push(format!("{name}: {error}")),
            }
        }
        bail!("Could not load libmpv2 ({})", errors.join("; "))
    }

    fn error(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.error_string)(code)) }
            .to_string_lossy()
            .into_owned()
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code < 0 {
            bail!("{}", self.error(code));
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires libmpv2"]
fn library_outlives_clients_but_wakeups_follow_the_calling_thread() {
    let first = Api::load().unwrap();
    let library = Arc::downgrade(&first.library);
    drop(first);
    let retained = library.upgrade().expect("libmpv unloaded between clients");
    std::thread::spawn(move || {
        let next = Api::load().unwrap();
        assert!(Arc::ptr_eq(&retained, &next.library));
        assert_eq!(next.owner.id(), std::thread::current().id());
    })
    .join()
    .unwrap();
}

pub(super) enum PlaybackEvent {
    Loaded,
    /// The first frame or sample after loading or seeking is out.
    Restarted,
    Eof,
    Error(String),
}

pub(super) struct Mpv {
    api: Arc<Api>,
    handle: NonNull<c_void>,
}

impl Mpv {
    /// Wakes the calling thread whenever libmpv has events for it.
    pub fn new(options: &[(&CStr, &CStr)]) -> Result<Self> {
        let api = Api::load()?;
        let handle = NonNull::new(unsafe { (api.create)() }).context("mpv_create failed")?;
        let mpv = Self { api, handle };
        let defaults = [
            (c"config", c"no"),
            (c"load-scripts", c"no"),
            (c"ytdl", c"no"),
            (c"sub-auto", c"no"),
            (c"audio-file-auto", c"no"),
            (c"load-unsafe-playlists", c"no"),
            // Beatmap files have no extension. Never resolve a playlist or fetch external URLs.
            (c"demuxer", c"+lavf"),
            (
                c"demuxer-lavf-o",
                cr#"protocol_whitelist=pipe,format_whitelist="aac,ac3,aiff,ape,asf,avi,dts,eac3,flac,flv,matroska,webm,mov,mp3,mpeg,mpegts,ogg,wav,wv""#,
            ),
            (c"idle", c"yes"),
            // The default keeps the output open for a next file. It then reports the end while
            // the last quarter second still plays, and writes one decoded window into another's file.
            (c"gapless-audio", c"no"),
            (c"hr-seek", c"yes"),
            (c"terminal", c"no"),
            (c"input-default-bindings", c"no"),
        ];
        for (name, value) in defaults.into_iter().chain(options.iter().copied()) {
            mpv.api
                .check(unsafe {
                    (mpv.api.set_option_string)(handle.as_ptr(), name.as_ptr(), value.as_ptr())
                })
                .with_context(|| format!("mpv option {}", name.to_string_lossy()))?;
        }
        mpv.api
            .check(unsafe { (mpv.api.initialize)(handle.as_ptr()) })?;
        unsafe {
            (mpv.api.set_wakeup_callback)(
                handle.as_ptr(),
                Some(wake_owner),
                ptr::from_ref(&mpv.api.owner).cast_mut().cast(),
            )
        };
        Ok(mpv)
    }

    pub fn set(&self, name: &CStr, value: &CStr) -> Result<()> {
        self.api
            .check(unsafe {
                (self.api.set_property_string)(self.handle.as_ptr(), name.as_ptr(), value.as_ptr())
            })
            .with_context(|| format!("mpv property {}", name.to_string_lossy()))
    }

    pub fn number(&self, name: &CStr) -> Option<f64> {
        let mut value = 0.0_f64;
        let status = unsafe {
            (self.api.get_property)(
                self.handle.as_ptr(),
                name.as_ptr(),
                FORMAT_DOUBLE,
                ptr::from_mut(&mut value).cast(),
            )
        };
        (status >= 0 && value.is_finite()).then_some(value)
    }

    pub fn text(&self, name: &CStr) -> Option<String> {
        let value = NonNull::new(unsafe {
            (self.api.get_property_string)(self.handle.as_ptr(), name.as_ptr())
        })?;
        // libmpv allocates this string. Copy it before releasing it with mpv_free.
        let owned = unsafe { CStr::from_ptr(value.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.api.free)(value.as_ptr().cast()) };
        Some(owned)
    }

    pub fn wait_for_load(&self, timeout: std::time::Duration) -> bool {
        let start = std::time::Instant::now();
        while let Some(remaining) = timeout.checked_sub(start.elapsed()) {
            let event =
                unsafe { &*(self.api.wait_event)(self.handle.as_ptr(), remaining.as_secs_f64()) };
            match event.id {
                EVENT_FILE_LOADED => return true,
                EVENT_NONE | EVENT_SHUTDOWN | EVENT_END_FILE => return false,
                _ => {}
            }
        }
        false
    }

    pub fn boolean(&self, name: &CStr) -> Option<bool> {
        let mut value: c_int = 0;
        let status = unsafe {
            (self.api.get_property)(
                self.handle.as_ptr(),
                name.as_ptr(),
                FORMAT_FLAG,
                ptr::from_mut(&mut value).cast(),
            )
        };
        (status >= 0).then_some(value != 0)
    }

    pub fn command(&self, args: &[&CStr]) -> Result<()> {
        let args: Vec<_> = args
            .iter()
            .map(|arg| arg.as_ptr())
            .chain([ptr::null()])
            .collect();
        self.api
            .check(unsafe { (self.api.command)(self.handle.as_ptr(), args.as_ptr()) })
    }

    pub fn load(&self, path: &Path, start: f64) -> Result<()> {
        let path = path.canonicalize()?;
        let path = CString::new(path.as_os_str().as_encoded_bytes())?;
        self.set(c"start", &number(start))?;
        self.command(&[c"loadfile", &path, c"replace"])
            .context("mpv loadfile")
    }

    pub fn seek(&self, seconds: f64) -> Result<()> {
        self.command(&[c"seek", &number(seconds), c"absolute+exact"])
            .context("mpv seek")
    }

    pub fn events(&self) -> Vec<PlaybackEvent> {
        let mut events = Vec::new();
        loop {
            let event = unsafe { &*(self.api.wait_event)(self.handle.as_ptr(), 0.0) };
            match event.id {
                EVENT_NONE => break,
                EVENT_SHUTDOWN => events.push(PlaybackEvent::Error("mpv shut down".into())),
                EVENT_END_FILE if !event.data.is_null() => {
                    let end = unsafe { &*event.data.cast::<EndFile>() };
                    match end.reason {
                        END_FILE_REASON_EOF => events.push(PlaybackEvent::Eof),
                        END_FILE_REASON_ERROR => {
                            events.push(PlaybackEvent::Error(self.api.error(end.error)));
                        }
                        _ => {}
                    }
                }
                EVENT_FILE_LOADED => events.push(PlaybackEvent::Loaded),
                EVENT_PLAYBACK_RESTART => events.push(PlaybackEvent::Restarted),
                _ => {}
            }
        }
        events
    }

    pub fn render_context(&self) -> Result<RenderContext> {
        let mut context = ptr::null_mut();
        let mut params = [
            RenderParam::string(RENDER_PARAM_API_TYPE, c"sw"),
            RenderParam::END,
        ];
        self.api.check(unsafe {
            (self.api.render_context_create)(
                &mut context,
                self.handle.as_ptr(),
                params.as_mut_ptr(),
            )
        })?;
        let handle = NonNull::new(context).context("mpv render context is null")?;
        Ok(RenderContext {
            api: self.api.clone(),
            handle,
            listener: None,
        })
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe {
            (self.api.set_wakeup_callback)(self.handle.as_ptr(), None, ptr::null_mut());
            (self.api.terminate_destroy)(self.handle.as_ptr())
        }
    }
}

pub(super) struct RenderContext {
    api: Arc<Api>,
    handle: NonNull<c_void>,
    listener: Option<Box<std::thread::Thread>>,
}

// SAFETY: libmpv2 permits moving a software render context between threads.
// A single worker owns all render calls and frees the context before Mpv drops.
unsafe impl Send for RenderContext {}

impl RenderContext {
    pub fn listen(&mut self) {
        // Keep the callback address stable even if the context moves.
        let thread = self
            .listener
            .get_or_insert_with(|| Box::new(std::thread::current()));
        unsafe {
            (self.api.render_context_set_update_callback)(
                self.handle.as_ptr(),
                Some(wake_owner),
                ptr::from_ref(thread.as_ref()).cast_mut().cast(),
            )
        };
    }

    pub fn updated(&self) -> bool {
        unsafe { (self.api.render_context_update)(self.handle.as_ptr()) & RENDER_UPDATE_FRAME != 0 }
    }

    /// Draws the current frame as rows of BGR0 pixels, `stride` bytes apart. The fourth
    /// byte of each pixel is undefined. libmpv is fastest when the buffer and the stride are
    /// aligned to 64 bytes.
    pub fn render(
        &self,
        width: u32,
        height: u32,
        mut stride: usize,
        pixels: &mut [u8],
    ) -> Result<()> {
        anyhow::ensure!(
            stride >= width as usize * 4 && pixels.len() >= stride * height as usize,
            "video buffer is too small"
        );
        let mut size = [c_int::try_from(width)?, c_int::try_from(height)?];
        // The audio clock paces the video, so never wait for a frame's display time.
        let mut block: c_int = 0;
        let mut params = [
            RenderParam::value(RENDER_PARAM_BLOCK_FOR_TARGET_TIME, &mut block),
            RenderParam::value(RENDER_PARAM_SW_SIZE, &mut size),
            RenderParam::string(RENDER_PARAM_SW_FORMAT, c"bgr0"),
            RenderParam::value(RENDER_PARAM_SW_STRIDE, &mut stride),
            RenderParam(RENDER_PARAM_SW_POINTER, pixels.as_mut_ptr().cast()),
            RenderParam::END,
        ];
        self.api.check(unsafe {
            (self.api.render_context_render)(self.handle.as_ptr(), params.as_mut_ptr())
        })
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        unsafe {
            (self.api.render_context_set_update_callback)(
                self.handle.as_ptr(),
                None,
                ptr::null_mut(),
            );
            (self.api.render_context_free)(self.handle.as_ptr())
        }
    }
}

pub(super) fn number(value: f64) -> CString {
    CString::new(value.to_string()).expect("float formatting contains no NUL")
}

pub(super) fn flag(value: bool) -> &'static CStr {
    if value { c"yes" } else { c"no" }
}
