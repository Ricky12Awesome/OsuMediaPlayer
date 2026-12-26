use super::ffi::{Mpv, PlaybackEvent, RenderContext, flag};
use anyhow::Result;
use gpui::{ImageFrame, RenderImage};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const RESYNC_INTERVAL: Duration = Duration::from_millis(500);
const MAX_DRIFT: f64 = 0.15;

#[repr(align(64))]
#[derive(Clone, Copy)]
struct AlignedRow {
    _bytes: [u8; 64],
}

#[derive(Default, PartialEq)]
pub(crate) struct VideoView {
    pub width: u32,
    pub height: u32,
    pub cover: bool,
    pub blur: f32,
    pub style: String,
    pub direction: String,
}

pub(super) struct Video {
    renderer: Renderer, // Joins and frees the render context before mpv drops.
    mpv: Mpv,
    offset: f64,
    loaded: bool,
    duration: Option<f64>,
    in_range: bool,
    // mpv has a frame from the current stay in range. Before that it renders black,
    // or the last frame of the previous stay.
    ready: bool,
    paused: bool,
    resync: bool,
    last_sync: Option<Instant>,
    cover: bool,
}

impl Video {
    pub fn new(path: &Path, offset: f64, position: f64) -> Result<Self> {
        anyhow::ensure!(offset.is_finite(), "invalid offset");
        let mpv = Mpv::new(&[
            (c"vo", c"libmpv"),
            // Each extra frame thread can retain a full decoded frame, even on pause.
            (c"vd-lavc-threads", c"4"),
            (c"aid", c"no"),
            (c"sid", c"no"),
            (c"pause", c"yes"),
            (c"keep-open", c"yes"),
            // Pausing at the end would leave the video paused after seeking back.
            (c"keep-open-pause", c"no"),
        ])?;
        let renderer = Renderer::new(mpv.render_context()?)?;
        mpv.load(path, (position - offset).max(0.0))?;
        Ok(Self {
            renderer,
            mpv,
            offset,
            loaded: false,
            duration: None,
            in_range: false,
            ready: false,
            paused: true,
            resync: true,
            last_sync: None,
            cover: false,
        })
    }

    pub fn sync(&mut self, audio_position: f64, paused: bool) -> Result<()> {
        for event in self.mpv.events() {
            match event {
                PlaybackEvent::Loaded => {
                    self.loaded = true;
                    self.duration = self.mpv.number(c"duration");
                }
                PlaybackEvent::Restarted => self.ready = true,
                // keep-open holds the file at its end.
                PlaybackEvent::Eof => {}
                PlaybackEvent::Error(error) => anyhow::bail!("{error}"),
            }
        }
        let target = audio_position - self.offset;
        self.in_range =
            self.loaded && target >= 0.0 && self.duration.is_none_or(|duration| target < duration);
        if self.in_range {
            let check = !paused
                && self
                    .last_sync
                    .is_none_or(|time| time.elapsed() >= RESYNC_INTERVAL);
            if check || self.resync {
                self.last_sync = Some(Instant::now());
            }
            if self.resync || (check && self.drifted(target)) {
                self.mpv.seek(target)?;
                self.resync = false;
            }
        } else {
            self.resync = true;
            self.ready = false;
        }
        self.set_paused(paused || !self.in_range)
    }

    fn drifted(&self, target: f64) -> bool {
        // A container can outlast its video stream. There is no later frame to seek to then.
        !self.mpv.boolean(c"eof-reached").unwrap_or(false)
            && self
                .mpv
                .number(c"time-pos")
                .is_some_and(|position| (target - position).abs() > MAX_DRIFT)
    }

    fn set_paused(&mut self, paused: bool) -> Result<()> {
        if paused != self.paused {
            self.mpv.set(c"pause", flag(paused))?;
            self.paused = paused;
        }
        Ok(())
    }

    pub fn seek(&mut self) {
        self.resync = true;
    }

    pub fn visible(&self) -> bool {
        self.in_range && self.ready
    }

    pub fn frame(&mut self, view: &Arc<VideoView>) -> Result<Option<Arc<RenderImage>>> {
        if self.cover != view.cover {
            self.mpv
                .set(c"panscan", if view.cover { c"1" } else { c"0" })?;
            self.cover = view.cover;
        }
        let visible =
            self.visible() && (1..=8192).contains(&view.width) && (1..=8192).contains(&view.height);
        self.renderer.frame(visible.then(|| view.clone()))
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // Let mpv retire outstanding frames while the renderer still services
        // callbacks. Freeing an active render context can stall on the last frame.
        let _ = self.mpv.command(&[c"stop"]);
    }
}

// libmpv can block a synchronous client call until a pending video frame
// is presented. Service the render callback independently of the audio clock.
struct Renderer {
    state: Arc<Mutex<RenderState>>,
    worker: Option<JoinHandle<()>>,
}

type Request = Option<Arc<VideoView>>;

#[derive(Default)]
struct RenderState {
    request: Request,
    frame: Option<Result<Arc<RenderImage>>>,
    closed: bool,
}

impl Renderer {
    fn new(mut context: RenderContext) -> Result<Self> {
        let state = Arc::new(Mutex::new(RenderState::default()));
        let inbox = state.clone();
        let owner = thread::current();
        let worker = thread::Builder::new()
            .name("mpv-render".into())
            .spawn(move || {
                context.listen();
                let mut pixels = Vec::new();
                let mut previous = None;
                loop {
                    let request = {
                        let state = inbox.lock().unwrap();
                        if state.closed {
                            return;
                        }
                        state.request.clone()
                    };
                    if context.updated() || previous != request {
                        // Retire hidden frames too, so delayed videos can still seek.
                        let image = if let Some(view) = &request {
                            render(&context, &mut pixels, view.width, view.height).map(|frame| {
                                crate::artwork::blur_frame(
                                    &frame,
                                    view.blur,
                                    &view.style,
                                    &view.direction,
                                )
                                .unwrap_or(frame)
                            })
                        } else {
                            render(&context, &mut pixels, 1, 1)
                        };
                        let mut state = inbox.lock().unwrap();
                        if state.request == request && (request.is_some() || image.is_err()) {
                            state.frame = Some(image);
                            owner.unpark();
                        }
                        previous = request;
                    }
                    thread::park();
                }
            })?;
        Ok(Self {
            state,
            worker: Some(worker),
        })
    }

    fn frame(&self, request: Request) -> Result<Option<Arc<RenderImage>>> {
        let mut state = self.state.lock().unwrap();
        if state.request != request {
            state.request = request;
            state.frame = None;
            self.worker.as_ref().unwrap().thread().unpark();
        }
        state.frame.take().transpose()
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.state.lock().unwrap().closed = true;
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

fn render(
    context: &RenderContext,
    pixels: &mut Vec<AlignedRow>,
    width: u32,
    height: u32,
) -> Result<Arc<RenderImage>> {
    let row_bytes = width as usize * 4;
    let stride = row_bytes.next_multiple_of(64);
    pixels.resize(
        stride / 64 * height as usize,
        AlignedRow { _bytes: [0; 64] },
    );
    // SAFETY: AlignedRow is 64 initialized bytes without padding.
    let pixels = unsafe {
        std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), stride * height as usize)
    };
    context.render(width, height, stride, pixels)?;
    let mut bgra = Vec::with_capacity(row_bytes * height as usize);
    for row in pixels.chunks_exact(stride) {
        bgra.extend_from_slice(&row[..row_bytes]);
    }
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let frame = ImageFrame::from_bgra(width, height, bgra, Duration::ZERO)
        .map_err(|error| anyhow::anyhow!("GPUI video frame: {error:?}"))?;
    Ok(Arc::new(RenderImage::from_frames([frame])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the generated tests/environment fixture and libmpv2"]
    fn plays_again_after_running_out_of_frames() {
        let path = crate::player::tests::fixture("video", ".mp4");
        let mut video = Video::new(&path, 0., 9.5).unwrap();
        let view = Arc::new(VideoView {
            width: 96,
            height: 64,
            ..Default::default()
        });
        let mut play = |from: f64, seconds: f64| {
            let start = Instant::now();
            let mut frames = 0;
            while start.elapsed().as_secs_f64() < seconds {
                // Containers can claim to outlast their video stream.
                video.duration = None;
                video
                    .sync(from + start.elapsed().as_secs_f64(), false)
                    .unwrap();
                frames += usize::from(video.frame(&view).unwrap().is_some());
                thread::sleep(Duration::from_millis(4));
            }
            video.seek();
            frames
        };
        play(9.5, 1.);
        let frames = play(1., 1.5);
        assert!(frames > 10, "{frames} frames in 1.5 s of a 12 fps video");
    }
}
