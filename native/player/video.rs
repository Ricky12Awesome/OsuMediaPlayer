use super::ffi::{Api, Mpv, PlaybackEvent, RenderContext, RenderParam, flag, number};
use anyhow::Result;
use gpui::{ImageFrame, RenderImage};
use std::{
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const RESYNC_INTERVAL: Duration = Duration::from_millis(500);
const MAX_DRIFT: f64 = 0.15;

#[repr(align(64))]
#[derive(Clone, Copy)]
struct AlignedRow {
    _bytes: [u8; 64],
}

pub(super) struct Video {
    context: RenderContext, // Must drop before its mpv handle.
    mpv: Mpv,
    offset: f64,
    loaded: bool,
    visible: bool,
    paused: bool,
    eof: bool,
    resync: bool,
    last_sync: Option<Instant>,
    pixels: Vec<AlignedRow>,
    render_size: Option<(u32, u32)>,
    cover: bool,
}

impl Video {
    pub fn new(api: Rc<Api>, path: &Path, offset: f64, position: f64, speed: f64) -> Result<Self> {
        let mpv = Mpv::new(
            api,
            &[
                (c"vo", c"libmpv"),
                (c"aid", c"no"),
                (c"sid", c"no"),
                (c"pause", c"yes"),
                (c"keep-open", c"yes"),
            ],
        )?;
        let context = mpv.render_context()?;
        mpv.set(c"speed", &number(speed))?;
        mpv.load(path, (position - offset).max(0.0))?;
        Ok(Self {
            context,
            mpv,
            offset,
            loaded: false,
            visible: false,
            paused: true,
            eof: false,
            resync: true,
            last_sync: None,
            pixels: Vec::new(),
            render_size: None,
            cover: false,
        })
    }

    pub fn sync(&mut self, audio_position: f64, paused: bool) -> Result<()> {
        for event in self.mpv.events() {
            match event {
                PlaybackEvent::Loaded => self.loaded = true,
                PlaybackEvent::Eof => self.eof = true,
                PlaybackEvent::Error(error) => anyhow::bail!("{error}"),
            }
        }
        let target = audio_position - self.offset;
        self.visible = self.loaded
            && target >= 0.0
            && self
                .mpv
                .number(c"duration")
                .is_none_or(|duration| target < duration);
        if self.visible {
            let drifted = self
                .last_sync
                .is_none_or(|time| time.elapsed() >= RESYNC_INTERVAL)
                && self
                    .mpv
                    .number(c"time-pos")
                    .is_some_and(|position| (target - position).abs() > MAX_DRIFT);
            if self.resync || (!paused && !self.eof && drifted) {
                self.mpv.seek(target)?;
                self.last_sync = Some(Instant::now());
                self.resync = false;
                self.eof = false;
            }
        } else {
            self.resync = true;
        }
        self.set_paused(paused || !self.visible || self.eof)
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        if paused != self.paused {
            self.mpv.set(c"pause", flag(paused))?;
            self.paused = paused;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn set_speed(&self, speed: f64) -> Result<()> {
        self.mpv.set(c"speed", &number(speed))
    }

    pub fn seek(&mut self) {
        self.resync = true;
        self.visible = false;
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn frame(
        &mut self,
        width: u32,
        height: u32,
        cover: bool,
    ) -> Result<Option<Arc<RenderImage>>> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Ok(None);
        }
        if self.cover != cover {
            self.mpv.set(c"panscan", if cover { c"1" } else { c"0" })?;
            self.cover = cover;
            self.render_size = None;
        }
        // Retire hidden frames as well so the video output cannot stall.
        let [width, height] = if self.visible {
            [width, height]
        } else {
            [1, 1]
        };
        let updated = self.context.updated();
        if !updated && (!self.visible || self.render_size == Some((width, height))) {
            return Ok(None);
        }
        let mut size = [width as i32, height as i32];
        let row_bytes = width as usize * 4;
        let mut stride = row_bytes.next_multiple_of(64);
        self.pixels.resize(
            stride / 64 * height as usize,
            AlignedRow { _bytes: [0; 64] },
        );
        let ptr = self.pixels.as_mut_ptr().cast::<u8>();
        let mut block_for_target_time = 0_i32;
        let mut params = [
            RenderParam::value(12, &mut block_for_target_time),
            RenderParam::value(17, &mut size),
            RenderParam::string(18, c"bgr0"),
            RenderParam::value(19, &mut stride),
            RenderParam(20, ptr.cast()),
            RenderParam::END,
        ];
        self.context.render(&mut params)?;
        self.render_size = Some((width, height));
        if !self.visible {
            return Ok(None);
        }
        let pixels = unsafe {
            std::slice::from_raw_parts(self.pixels.as_ptr().cast::<u8>(), stride * height as usize)
        };
        let mut bgra = Vec::with_capacity(row_bytes * height as usize);
        for row in pixels.chunks_exact(stride) {
            bgra.extend_from_slice(&row[..row_bytes]);
        }
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let frame = ImageFrame::from_bgra(width, height, bgra, Duration::ZERO)
            .map_err(|error| anyhow::anyhow!("GPUI video frame: {error:?}"))?;
        Ok(Some(Arc::new(RenderImage::from_frames([frame]))))
    }
}
