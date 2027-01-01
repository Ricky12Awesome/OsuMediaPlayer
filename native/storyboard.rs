//! Draws the storyboards that come with some maps: pictures that move with the song.
mod gpu;
mod images;
mod scene;
mod timeline;

use crate::{
    artwork::{self, Picture},
    model::Asset,
    player::VideoView,
};
use anyhow::Result;
use gpu::{Gpu, Texture};
use gpui::{ImageId, RenderImage};
use images::Images;
use scene::{Quad, SCREEN, Scene};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Everything is laid out around a screen of 16:9, which widescreen storyboards fill.
const WIDE: f32 = SCREEN[1] * 16.0 / 9.0;
/// How long the previous picture may stay after a jump, until the images have loaded.
const PATIENCE: Duration = Duration::from_millis(500);
/// Time passing by more than this, in milliseconds, is a jump.
const JUMP: f32 = 1000.0;

/// Where the storyboard of a song comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub root: PathBuf,
    /// The beatmap and then the storyboard that its set shares, which continues it.
    pub files: Vec<PathBuf>,
    pub images: Arc<Vec<Asset>>,
    pub background: Option<Asset>,
}

/// What to draw.
#[derive(Clone)]
pub struct Request {
    /// In seconds of the song.
    pub time: f64,
    pub view: VideoView,
    /// The frame that goes underneath instead of the background.
    pub video: Option<Arc<RenderImage>>,
}

/// A storyboard and the thread that reads and draws it.
pub struct Storyboard {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    frame: Option<Picture>,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Option<Request>>,
    frame: Mutex<Option<Result<Picture>>>,
    closed: AtomicBool,
}

impl Storyboard {
    /// Wakes the current thread for every frame.
    pub fn new(source: Arc<Source>) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        let inbox = shared.clone();
        let owner = thread::current();
        let worker = thread::Builder::new()
            .name("storyboard".into())
            .spawn(move || {
                let publish = |frame| {
                    *inbox.frame.lock().unwrap() = Some(frame);
                    owner.unpark();
                };
                if let Err(error) = run(&source, &inbox, |frame| publish(Ok(frame))) {
                    publish(Err(error));
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
            frame: None,
        })
    }

    /// The latest frame. Returns None until there is one, which is never for songs that turn
    /// out to have no storyboard.
    pub fn frame(&mut self, request: Request) -> Result<Option<Picture>> {
        *self.shared.request.lock().unwrap() = Some(request);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
        if let Some(frame) = self.shared.frame.lock().unwrap().take() {
            self.frame = Some(frame?);
        }
        Ok(self.frame.clone())
    }

    pub fn is_playing(&self) -> bool {
        self.frame.is_some()
    }
}

impl Drop for Storyboard {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

fn run(source: &Arc<Source>, shared: &Shared, mut publish: impl FnMut(Picture)) -> Result<()> {
    let scene = Scene::read(source, &shared.closed)?;
    let Some(scene) = scene.filter(|scene| !scene.sprites.is_empty()) else {
        return Ok(());
    };
    let mut artist = Artist::new(source, scene)?;
    while !shared.closed.load(Ordering::Relaxed) {
        let request = shared.request.lock().unwrap().clone();
        if let Some(request) = request
            && let Some(frame) = artist.draw(&request)?
        {
            publish(frame);
        }
        // Requests and images that arrive in the meantime end this right away.
        match artist.waiting {
            Some(since) => thread::park_timeout(PATIENCE.saturating_sub(since.elapsed())),
            None => thread::park(),
        }
    }
    Ok(())
}

struct Artist {
    scene: Scene,
    // Before the GPU, which its textures come from.
    images: Images,
    video: Option<Texture>,
    gpu: Gpu,
    time: f32,
    /// Since when images have been missing after a jump.
    waiting: Option<Instant>,
    drawn: Option<Drawn>,
}

/// What a frame consists of, to skip those that look the same.
#[derive(PartialEq)]
struct Drawn {
    view: VideoView,
    video: Option<ImageId>,
    /// How opaque the map's background is.
    background: f32,
    sprites: Vec<(u32, Quad)>,
}

impl Artist {
    fn new(source: &Arc<Source>, scene: Scene) -> Result<Self> {
        let gpu = Gpu::new()?;
        Ok(Self {
            images: Images::new(source, gpu.uploader())?,
            scene,
            video: None,
            gpu,
            time: f32::NEG_INFINITY,
            waiting: None,
            drawn: None,
        })
    }

    /// Returns None when there is nothing new to see.
    fn draw(&mut self, request: &Request) -> Result<Option<Picture>> {
        let view = request.view;
        if !(1..=8192).contains(&view.width) || !(1..=8192).contains(&view.height) {
            return Ok(None);
        }
        let time = (request.time * 1000.0) as f32;
        if !(0.0..JUMP).contains(&(time - self.time)) {
            self.waiting = Some(Instant::now());
        }
        self.time = time;
        self.images.update(&self.scene.sprites, time);

        let images = &self.images;
        let background = images.background();
        let opacity = match request.video {
            Some(_) => 0.0,
            None => self.scene.background(time),
        };
        let mut missing = opacity > 0.0 && images.is_missing(background);
        let sprites = self.scene.sprites.iter().filter_map(|sprite| {
            sprite.quad(time, |image| {
                missing |= images.is_missing(image);
                images.get(image).map(|texture| texture.size)
            })
        });
        let drawn = Drawn {
            view,
            video: request.video.as_ref().map(|video| video.id),
            sprites: sprites.collect(),
            background: images.get(background).map_or(0.0, |_| opacity),
        };
        if missing && self.waiting.is_some_and(|since| since.elapsed() < PATIENCE) {
            return Ok(None);
        }
        self.waiting = None;
        if self.drawn.as_ref() == Some(&drawn) {
            return Ok(None);
        }

        let old = self.drawn.as_ref().and_then(|drawn| drawn.video);
        if let Some(video) = &request.video
            && old != Some(video.id)
            && let Some(pixels) = video.as_bytes(0)
        {
            let size = video.size(0);
            let size = [size.width.0 as u32, size.height.0 as u32];
            self.gpu.uploader().replace(&mut self.video, size, pixels);
        }
        let (backdrop, opacity) = match &request.video {
            Some(_) => (self.video.as_ref(), 1.0),
            None => (images.get(background), drawn.background),
        };
        let layout = Layout::new(view, self.scene.widescreen, request.video.is_some());
        let mut quads = Vec::with_capacity(drawn.sprites.len() + 1);
        let mut batches = Vec::new();
        if let Some(texture) = backdrop {
            quads.push(cover(view, texture.size, opacity));
            batches.push((texture, 0..1, [0, 0, view.width, view.height]));
        }
        let mut last = None;
        for (image, quad) in &drawn.sprites {
            let Some(texture) = images.get(*image) else {
                continue;
            };
            quads.push(layout.place(quad));
            let end = quads.len() as u32;
            match batches.last_mut() {
                Some((_, range, _)) if last == Some(*image) => range.end = end,
                _ => batches.push((texture, end - 1..end, layout.clip)),
            }
            last = Some(*image);
        }
        let size = [view.width, view.height];
        let pixels = self.gpu.draw(size, &quads, &batches)?;
        self.drawn = Some(drawn);
        let frame = artwork::frame(view.width, view.height, pixels)?;
        Ok(Some(Picture::new(frame, view.blur)))
    }
}

/// Where a storyboard goes in a view.
#[derive(Debug, PartialEq)]
struct Layout {
    /// From its coordinates to clip space, which reaches from -1 to 1 with up being positive.
    scale: [f32; 2],
    /// The part it may draw to, in pixels.
    clip: [u32; 4],
}

impl Layout {
    fn new(view: VideoView, widescreen: bool, video: bool) -> Self {
        let size = [view.width as f32, view.height as f32];
        let width = if widescreen { WIDE } else { SCREEN[0] };
        let scale = if view.cover {
            // The same crop as for a video or background of 16:9.
            (size[0] / WIDE).max(size[1] / SCREEN[1])
        } else {
            // Videos are wider than the storyboard may be, and they have to line up.
            let width = if video { WIDE } else { width };
            (size[0] / width).min(size[1] / SCREEN[1])
        };
        let span = |length: f32, size: f32| {
            let start = ((size - length * scale) / 2.0)
                .round()
                .clamp(0.0, size - 1.0);
            [start as u32, (size - start * 2.0).max(1.0) as u32]
        };
        let [x, width] = span(width, size[0]);
        let [y, height] = span(SCREEN[1], size[1]);
        Self {
            scale: [2.0 * scale / size[0], -2.0 * scale / size[1]],
            clip: [x, y, width, height],
        }
    }

    fn place(&self, quad: &Quad) -> Quad {
        let scale = |[x, y]: [f32; 2]| [x * self.scale[0], y * self.scale[1]];
        let [x, y] = quad.corner;
        Quad {
            corner: scale([x - SCREEN[0] / 2.0, y - SCREEN[1] / 2.0]),
            across: scale(quad.across),
            down: scale(quad.down),
            ..*quad
        }
    }
}

/// Fills the view with an image of this size, cutting off what is too much.
fn cover(view: VideoView, size: [f32; 2], opacity: f32) -> Quad {
    let [x, y] = [view.width as f32 / size[0], view.height as f32 / size[1]];
    let scale = x.max(y);
    let [x, y] = [scale / x, scale / y];
    Quad {
        corner: [-x, y],
        across: [2.0 * x, 0.0],
        down: [0.0, -2.0 * y],
        color: [opacity; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artwork::{Blur, BlurStyle};
    use image::{Rgba, RgbaImage};

    fn view(width: u32, height: u32, cover: bool) -> VideoView {
        VideoView {
            width,
            height,
            cover,
            ..VideoView::default()
        }
    }

    #[test]
    fn storyboards_line_up_with_the_screen_they_were_made_for() {
        let clip = |view, widescreen, video| Layout::new(view, widescreen, video).clip;
        for cover in [false, true] {
            let full = view(1920, 1080, cover);
            assert_eq!(clip(full, true, false), [0, 0, 1920, 1080]);
            assert_eq!(clip(full, false, false), [240, 0, 1440, 1080]);
        }
        // A tall view cuts the sides off while covered, and has bars above and below otherwise.
        assert_eq!(clip(view(800, 900, true), true, false), [0, 0, 800, 900]);
        assert_eq!(clip(view(800, 900, false), true, false), [0, 225, 800, 450]);
        assert_eq!(
            clip(view(800, 900, false), false, false),
            [0, 150, 800, 600]
        );
        // Next to a video it stays as small as that.
        assert_eq!(
            clip(view(800, 900, false), false, true),
            [100, 225, 600, 450]
        );
        assert_eq!(clip(view(1, 1, false), false, false), [0, 0, 1, 1]);

        let center = Quad {
            corner: [320.0, 240.0],
            across: [320.0, 0.0],
            down: [0.0, 240.0],
            ..Quad::default()
        };
        let placed = Layout::new(view(1920, 1080, true), true, false).place(&center);
        assert_eq!((placed.corner, placed.down), ([0.0, 0.0], [0.0, -1.0]));
        assert!((placed.across[0] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn backgrounds_fill_the_view() {
        let quad = cover(view(200, 100, false), [100.0, 100.0], 0.5);
        assert_eq!((quad.corner, quad.down), ([-1.0, 2.0], [0.0, -4.0]));
        assert_eq!((quad.across, quad.color), ([2.0, 0.0], [0.5; 4]));
    }

    /// A library with these images and one map.
    fn library(events: &str, images: &[(&str, RgbaImage)]) -> (tempfile::TempDir, Source) {
        let root = tempfile::tempdir().unwrap();
        let store = |index: usize, bytes: &[u8]| {
            let hash = format!("{index:064x}");
            let path = crate::model::media_path(root.path(), &hash).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            (hash, path)
        };
        let images = images.iter().enumerate().map(|(index, (name, image))| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            Asset {
                name: (*name).into(),
                hash: store(index + 1, bytes.get_ref()).0,
            }
        });
        let images: Vec<_> = images.collect();
        let (_, map) = store(0, format!("[Events]\n{events}").as_bytes());
        let source = Source {
            root: root.path().into(),
            files: vec![map],
            background: images.iter().find(|image| image.name == "bg.png").cloned(),
            images: Arc::new(images),
        };
        (root, source)
    }

    /// Waits for the frame that `matches`, by its pixels as BGRA.
    fn wait(
        storyboard: &mut Storyboard,
        request: &Request,
        matches: impl Fn(&[[u8; 4]]) -> bool,
    ) -> Picture {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Some(frame) = storyboard.frame(request.clone()).unwrap()
                && matches(frame.image.as_bytes(0).unwrap().as_chunks().0)
            {
                return frame;
            }
            thread::park_timeout(Duration::from_millis(5));
        }
        panic!("No matching frame at {} s", request.time);
    }

    fn close(pixel: [u8; 4], expected: [u8; 4]) -> bool {
        pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn sprites_blend_over_the_background_or_the_video() {
        let solid = |color| RgbaImage::from_pixel(64, 48, Rgba(color));
        let events = "Sprite,Pass,TopLeft,\"half.png\",0,0\n F,0,0,4000,1\n S,0,0,,5\n\
            Sprite,Foreground,TopRight,\"white.png\",640,0\n F,0,0,4000,0.5\n S,0,0,,5\n\
            \x20P,0,0,,A\n C,0,0,,0,255,0\n\
            Sprite,Foreground,TopLeft,\"white.png\",600,300\n F,0,0,4000,1\n S,0,0,,5\n\
            Sprite,Foreground,Centre,\"broken.png\",320,240\n F,0,0,4000,1\n";
        let images = [
            ("bg.png", solid([100, 50, 200, 255])),
            ("half.png", solid([255, 0, 0, 128])),
            ("white.png", solid([255; 4])),
        ];
        let (_root, mut source) = library(events, &images);
        Arc::make_mut(&mut source.images).insert(
            1,
            Asset {
                name: "broken.png".into(),
                hash: "f".repeat(64),
            },
        );
        let mut storyboard = Storyboard::new(Arc::new(source)).unwrap();
        let mut request = Request {
            time: 1.0,
            view: view(160, 90, true),
            video: None,
        };
        let pixel = |pixels: &[[u8; 4]], x: usize, y: usize| pixels[y * 160 + x];
        let frame = wait(&mut storyboard, &request, |pixels| {
            pixels.iter().all(|pixel| pixel[3] == 255)
                && close(pixel(pixels, 40, 20), [100, 25, 178, 255])
                && close(pixel(pixels, 120, 20), [200, 178, 100, 255])
                && close(pixel(pixels, 138, 80), [255; 4])
                // Nothing leaves the 4:3 in the middle.
                && close(pixel(pixels, 150, 80), [200, 50, 100, 255])
        });
        // Nothing moves, so there is nothing to draw again.
        request.time = 1.5;
        for _ in 0..20 {
            let same = storyboard.frame(request.clone()).unwrap().unwrap();
            assert_eq!(same.image.id, frame.image.id);
            thread::sleep(Duration::from_millis(2));
        }
        // Everything is over by now, and the video hides the background.
        request.time = 5.0;
        request.video = Some(artwork::frame(2, 1, [[9, 8, 7, 255]; 2].concat()).unwrap());
        wait(&mut storyboard, &request, |pixels| {
            pixels.iter().all(|pixel| close(*pixel, [9, 8, 7, 255]))
        });
        request.video = None;
        request.view.blur = Blur {
            amount: 4.0,
            style: BlurStyle::Classic,
            glass: 24.0,
            ..Blur::default()
        };
        request.time = 1.0;
        assert!(frame.glass.is_none());
        let frame = wait(&mut storyboard, &request, |pixels| {
            (110..250).contains(&pixel(pixels, 138, 80)[2])
        });
        // The panels show a copy of the sprites, not only of what is underneath.
        let glass = frame.glass.unwrap();
        let size = glass.size(0);
        let at = size.height.0 / 4 * size.width.0 + size.width.0 / 4;
        let [blue, _, red, _] = glass.as_bytes(0).unwrap().as_chunks::<4>().0[at as usize];
        assert!(red > blue, "{red} {blue}");
    }

    #[test]
    fn songs_without_sprites_finish_without_a_frame() {
        let (_root, source) = library("0,0,\"bg.png\",0,0\n", &[]);
        let mut storyboard = Storyboard::new(Arc::new(source)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !storyboard.worker.as_ref().unwrap().is_finished() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        let request = Request {
            time: 0.0,
            view: view(160, 90, true),
            video: None,
        };
        assert!(storyboard.frame(request).unwrap().is_none());
    }

    #[test]
    fn unreadable_maps_are_reported_once() {
        let source = Source {
            files: vec!["missing".into()],
            ..Source::default()
        };
        let mut storyboard = Storyboard::new(Arc::new(source)).unwrap();
        let _ = storyboard.worker.take().unwrap().join();
        let request = Request {
            time: 0.0,
            view: view(160, 90, true),
            video: None,
        };
        assert!(storyboard.frame(request.clone()).is_err());
        assert!(storyboard.frame(request).unwrap().is_none());
    }
}
