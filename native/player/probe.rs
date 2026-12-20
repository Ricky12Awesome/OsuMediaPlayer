use super::ffi::{Api, Mpv};
use std::{path::Path, time::Duration};

#[derive(Default)]
pub(crate) struct Probe {
    pub duration: Option<f64>,
    pub resolution: Option<(u32, u32)>,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub bitrate: Option<f64>,
}

pub(crate) fn read(path: &Path, video: bool) -> Option<Probe> {
    let mpv = Mpv::new(
        Api::load().ok()?,
        &[
            (c"pause", c"yes"),
            (c"ao", c"null"),
            (c"vo", c"null"),
            (c"osc", c"no"),
            (c"autoload-files", c"no"),
            (c"audio-display", c"no"),
            (c"sid", c"no"),
            (c"aid", if video { c"no" } else { c"auto" }),
            (c"vid", if video { c"auto" } else { c"no" }),
        ],
    )
    .ok()?;
    mpv.load(path, 0.).ok()?;
    if !mpv.wait_for_load(Duration::from_secs(3)) {
        return None;
    }
    let mut probe = Probe {
        duration: mpv.number(c"duration").filter(|n| *n >= 0.),
        ..Default::default()
    };
    if video {
        let positive = |key| mpv.number(key).filter(|n| *n > 0.);
        probe.resolution = positive(c"width")
            .zip(positive(c"height"))
            .map(|(w, h)| (w as u32, h as u32));
        probe.fps = positive(c"container-fps");
        probe.bitrate = positive(c"video-bitrate");
        probe.codec = mpv.text(c"video-format");
    }
    Some(probe)
}
