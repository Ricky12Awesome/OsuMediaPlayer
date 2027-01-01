use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use gpui::{App, Hsla, ImageFrame, RenderImage};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, imageops};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlurStyle {
    #[default]
    None,
    Classic,
    Frosted,
    Focus,
    Directional,
}

impl BlurStyle {
    pub const ALL: &[(Self, &str)] = &[
        (Self::None, "None"),
        (Self::Classic, "Classic"),
        (Self::Frosted, "Frosted glass"),
        (Self::Focus, "Focus"),
        (Self::Directional, "Directional"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Horizontal,
    Vertical,
}

impl Direction {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Horizontal, "Horizontal"),
        (Self::Vertical, "Vertical"),
    ];
}

/// How the background artwork and video are blurred.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blur {
    pub amount: f32,
    pub style: BlurStyle,
    pub direction: Direction,
    /// How much further the part behind the panels is blurred. Zero leaves it alone.
    pub glass: f32,
}

impl Blur {
    fn enabled(self) -> bool {
        self.style != BlurStyle::None && self.amount.is_finite() && self.amount > 0.0
    }
}

/// An image for the background, and the blurred copy of it that shows through the panels.
#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub glass: Option<Arc<RenderImage>>,
}

impl Picture {
    pub fn new(image: Arc<RenderImage>, blur: Blur) -> Self {
        let image = blur_frame(&image, blur).unwrap_or(image);
        let glass = glass_frame(&image, blur.glass);
        Self { image, glass }
    }
}

/// Every color in the interface. Artwork tints it; the layout never picks its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    // The accent, its hover shade, a soft shade for text, and what sits on top of it.
    pub accent: Hsla,
    pub bright: Hsla,
    pub pale: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    // Text, from strongest to faintest.
    pub text: Hsla,
    pub dim: Hsla,
    pub faint: Hsla,
    // Surfaces, from back to front.
    pub app: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    // Translucent layers that read the same on any surface.
    pub field: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub track: Hsla,
    // The gradient behind songs without artwork.
    pub art: [Hsla; 2],
}

impl gpui::Global for Theme {}

/// The theme of the frame being drawn.
pub fn theme(cx: &App) -> Theme {
    cx.try_global().copied().unwrap_or_default()
}

impl Default for Theme {
    fn default() -> Self {
        Self::new([333.0, 100.0, 70.0], [270.0, 18.0], [270.0, 32.0])
    }
}

impl Theme {
    fn new(accent: [f32; 3], surface: [f32; 2], art: [f32; 2]) -> Self {
        let [hue, saturation, light] = accent;
        let [tint, depth] = surface;
        let layer = |alpha| hsl(tint, depth + 10.0, 78.0, alpha);
        let accent = hsl(hue, saturation, light, 1.0);
        // Blues and purples are far darker than a yellow of the same lightness.
        let on_accent = if luminance(accent) > 0.19 { 6.0 } else { 98.0 };
        Self {
            accent,
            bright: hsl(hue, saturation, 76.0, 1.0),
            pale: hsl(hue, (saturation - 4.0).min(82.0), 84.0, 1.0),
            on_accent: hsl(hue, 60.0, on_accent, 1.0),
            danger: hsl(346.0, 58.0, 48.0, 1.0),
            text: hsl(tint, 20.0, 95.0, 1.0),
            dim: hsl(tint, 13.0, 71.0, 1.0),
            faint: hsl(tint, 10.0, 56.0, 1.0),
            app: hsl(tint, depth, 6.0, 1.0),
            panel: hsl(tint, depth, 9.0, 1.0),
            raised: hsl(tint, depth, 14.0, 1.0),
            field: layer(0.07),
            hover: layer(0.09),
            border: layer(0.11),
            track: layer(0.2),
            art: [
                hsl(tint, saturation.min(60.0), 34.0, 1.0),
                hsl(art[0], art[1], 18.0, 1.0),
            ],
        }
    }
}

/// Decodes an image whose colors are premultiplied, so that scaling it cannot mix in the
/// arbitrary colors that files keep under transparent pixels.
fn decode(path: &Path) -> Option<DynamicImage> {
    const MAX_FILE: u64 = 32 * 1024 * 1024;
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 24_000_000
        || decoder.total_bytes() > 128 * 1024 * 1024
    {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder).ok()?;
    if !image.color().has_alpha() {
        return Some(image);
    }
    let mut image = image.into_rgba8();
    premultiply(&mut image);
    Some(image.into())
}

/// An image as storyboards draw it, with its colors premultiplied.
pub fn premultiplied(path: &Path) -> Option<RgbaImage> {
    decode(path).map(DynamicImage::into_rgba8)
}

fn premultiply(pixels: &mut [u8]) {
    for [color @ .., alpha] in pixels.as_chunks_mut::<4>().0 {
        for channel in color {
            *channel = ((u16::from(*channel) * u16::from(*alpha) + 127) / 255) as u8;
        }
    }
}

fn unpremultiply(pixels: &mut [u8]) {
    for [color @ .., alpha] in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(*alpha).max(1);
        for channel in color {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
}

/// Undoes what `decode` did to the colors.
fn into_rgba(image: DynamicImage) -> RgbaImage {
    let transparent = image.color().has_alpha();
    let mut image = image.into_rgba8();
    if transparent {
        unpremultiply(&mut image);
    }
    image
}

/// Enough for a row's artwork on a display with twice the pixel density.
const THUMBNAIL: u32 = 96;

fn render(image: RgbaImage) -> Option<Arc<RenderImage>> {
    let frame = ImageFrame::from_rgba(image, Duration::ZERO).ok()?;
    Some(Arc::new(RenderImage::from_frames([frame])))
}

/// Wraps opaque BGRA pixels that were rendered elsewhere.
pub fn frame(width: u32, height: u32, bgra: Vec<u8>) -> Result<Arc<RenderImage>> {
    let frame = ImageFrame::from_bgra(width, height, bgra, Duration::ZERO)
        .map_err(|error| anyhow::anyhow!("invalid frame: {error:?}"))?;
    Ok(Arc::new(RenderImage::from_frames([frame])))
}

/// Fills the stage for songs without artwork.
pub fn backdrop() -> Picture {
    static IMAGE: std::sync::OnceLock<Arc<RenderImage>> = std::sync::OnceLock::new();
    let image = IMAGE
        .get_or_init(|| {
            render(RgbaImage::from_fn(192, 192, |x, y| {
                let (x, y) = (x as f32 / 191., y as f32 / 191.);
                let radial = |cx: f32, cy: f32| {
                    let dx = (x - cx) / cx.max(1. - cx);
                    let dy = (y - cy) / cy.max(1. - cy);
                    (1. - (dx * dx + dy * dy).sqrt() / 0.84853).clamp(0., 1.)
                };
                let blue = radial(0.13, 0.67);
                let rose = radial(0.67, 0.17);
                let channel = |a: f32, b: f32, c: f32| {
                    ((a + (b - a) * blue) * (1. - rose) + c * rose).round() as u8
                };
                image::Rgba([
                    channel(41., 82., 138.),
                    channel(35., 75., 74.),
                    channel(57., 131., 121.),
                    255,
                ])
            }))
            .unwrap()
        })
        .clone();
    // It is too smooth for a blur to make a difference.
    Picture { image, glass: None }
}

pub fn load(path: &Path, blur: Blur) -> Option<(Picture, Theme)> {
    let mut image = decode(path)?;
    if image.width().max(image.height()) > 1920 {
        image = image.resize(1920, 1920, imageops::FilterType::Triangle);
    }
    let sample = into_rgba(image.resize_exact(64, 64, imageops::FilterType::Triangle));
    let theme = extract_theme(&sample).unwrap_or_default();
    let image = render(into_rgba(image))?;
    Some((Picture::new(image, blur), theme))
}

/// The middle square of the artwork, which is all that a list row shows.
pub fn thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    let image = decode(path)?;
    let (width, height) = (image.width(), image.height());
    let side = width.min(height);
    let square = image.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    let size = side.min(THUMBNAIL);
    render(into_rgba(square.thumbnail_exact(size, size)))
}

/// Processes the first frame. Returns None when the caller can retain its original frame.
fn blur_frame(image: &RenderImage, blur: Blur) -> Option<Arc<RenderImage>> {
    if !blur.enabled() {
        return None;
    }
    let (source, width) = pixels(image)?;
    if source.len() / 4 > 8_300_000 {
        return None;
    }
    render_bgra(blur_pixels(source, width, blur), width)
}

/// The first frame's BGRA pixels and width, unless it is empty.
fn pixels(image: &RenderImage) -> Option<(&[u8], usize)> {
    let width = usize::try_from(image.size(0).width.0).ok()?;
    let pixels = image.as_bytes(0)?;
    (width > 0 && !pixels.is_empty()).then_some((pixels, width))
}

fn render_bgra(pixels: Vec<u8>, width: usize) -> Option<Arc<RenderImage>> {
    let height = pixels.len() / 4 / width;
    frame(width as u32, height as u32, pixels).ok()
}

/// A blurred copy that is smaller than the image, which a blur hides once both are drawn at
/// the same size. That leaves so few pixels that a video can have one with every frame.
fn glass_frame(image: &RenderImage, amount: f32) -> Option<Arc<RenderImage>> {
    if !(amount.is_finite() && amount > 0.0) {
        return None;
    }
    let (source, width) = pixels(image)?;
    let height = source.len() / 4 / width;
    // Artwork and video of any resolution look alike when they fill the same window.
    let scale = (width as f32 / 1920.0).min(height as f32 / 1080.0);
    let sigma = amount * scale;
    // Strong blurs hide larger pixels. Under one pixel there is nothing to hide them.
    let step = if sigma < 1.0 {
        1
    } else {
        (sigma as usize / 2 + 2).min(16)
    };
    let (small, width) = shrink(source, width, step);
    let blur = Blur {
        amount: sigma / step as f32,
        style: BlurStyle::Classic,
        ..Blur::default()
    };
    render_bgra(blur_pixels(&small, width, blur), width)
}

#[derive(Default)]
struct Bucket {
    rgb: [f32; 3],
    count: usize,
}

const FALLBACK_HUE: f32 = 280.0;
/// Anything less saturated counts as gray.
const GRAY: f32 = 12.0;

/// Hue in degrees, then saturation and lightness in percent. HSL calls a white or black with
/// the faintest tint fully saturated, so the difference between the channels limits it here.
fn to_hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let light = (max + min) / 2.0;
    let delta = max - min;
    if delta == 0.0 {
        return [FALLBACK_HUE, 0.0, light * 100.0];
    }
    let hue = if max == r {
        (g - b) / delta
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    let saturation = (delta / (1.0 - (2.0 * light - 1.0).abs())).min(delta * 2.5);
    [
        (hue * 60.0).rem_euclid(360.0),
        saturation * 100.0,
        light * 100.0,
    ]
}

fn extract_theme(sample: &RgbaImage) -> Option<Theme> {
    // Keep buckets in first-occurrence order so the stable sort below resolves equal scores.
    let mut buckets: [Bucket; 25] = std::array::from_fn(|_| Bucket::default());
    let mut occupied = Vec::with_capacity(buckets.len());
    let mut total = [0.0; 3];
    let mut count = 0;
    for pixel in sample.pixels().filter(|pixel| pixel[3] >= 96) {
        let color = [pixel[0], pixel[1], pixel[2]].map(|value| f32::from(value) / 255.0);
        let [hue, saturation, _] = to_hsl(color);
        let key = if saturation < GRAY {
            24
        } else {
            ((hue + 7.5) % 360.0 / 15.0) as usize
        };
        let bucket = &mut buckets[key];
        if bucket.count == 0 {
            occupied.push(key);
        }
        bucket.count += 1;
        count += 1;
        for (channel, value) in color.into_iter().enumerate() {
            bucket.rgb[channel] += (value - bucket.rgb[channel]) / bucket.count as f32;
            total[channel] += value;
        }
    }
    if count == 0 {
        return None;
    }
    let average = total.map(|value| value / count as f32);
    let score = |bucket: &Bucket| {
        let [_, saturation, light] = to_hsl(bucket.rgb);
        let distance = bucket
            .rgb
            .into_iter()
            .zip(average)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            .sqrt()
            / 3.0_f32.sqrt();
        (bucket.count as f32 / count as f32).powf(0.45)
            * (0.16 + saturation * 0.0155)
            * (1.35 - (light - 46.0).abs() / 54.0)
            * (0.4 + distance * 1.6)
    };
    occupied.sort_by(|&a, &b| score(&buckets[b]).total_cmp(&score(&buckets[a])));
    let primary = &buckets[occupied[0]];
    let [primary_hue, saturation, light] = to_hsl(primary.rgb);
    let [secondary_hue, secondary_saturation, _] = occupied[1..]
        .iter()
        .map(|&key| &buckets[key])
        .find(|bucket| {
            let distance = (to_hsl(bucket.rgb)[0] - primary_hue).abs();
            distance.min(360.0 - distance) >= 32.0
                && bucket.count as f32 >= (primary.count as f32 * 0.06).max(2.0)
        })
        .or_else(|| occupied.get(1).map(|&key| &buckets[key]))
        .map_or_else(|| to_hsl(average), |bucket| to_hsl(bucket.rgb));

    let hue = if saturation >= GRAY {
        primary_hue
    } else {
        FALLBACK_HUE
    };
    let secondary_hue = if secondary_saturation >= GRAY {
        secondary_hue
    } else {
        (hue + 42.0) % 360.0
    };
    let surface_saturation = (saturation.max(24.0) * 0.42).clamp(12.0, 36.0);
    let accent_saturation = (saturation.max(48.0) + 12.0).clamp(58.0, 88.0);
    Some(Theme::new(
        [
            hue,
            accent_saturation,
            (light * 0.34 + 51.0).clamp(57.0, 68.0),
        ],
        [hue, surface_saturation],
        [secondary_hue, secondary_saturation.max(32.0)],
    ))
}

/// The WCAG relative luminance, from 0 for black to 1 for white.
fn luminance(color: Hsla) -> f32 {
    let color = gpui::Rgba::from(color);
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn hsl(hue: f32, saturation: f32, light: f32, alpha: f32) -> Hsla {
    Hsla {
        h: hue.round() / 360.0,
        s: saturation.round() / 100.0,
        l: light.round() / 100.0,
        a: alpha,
    }
}

/// Averages blocks of about `step` by `step` BGRA pixels. Returns the new pixels and width.
fn shrink(source: &[u8], width: usize, step: usize) -> (Vec<u8>, usize) {
    let source = source.as_chunks::<4>().0;
    let height = source.len() / width;
    let (columns, rows) = ((width / step).max(1), (height / step).max(1));
    let mut small = vec![0; columns * rows * 4];
    in_bands(&mut small, columns, |first, band| {
        for (index, row) in band.chunks_exact_mut(columns * 4).enumerate() {
            let y = first + index;
            let lines = y * height / rows..(y + 1) * height / rows;
            for (x, dest) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (left, right) = (x * width / columns, (x + 1) * width / columns);
                let (mut sums, mut weight) = ([0; 3], 0);
                for line in lines.clone() {
                    for &[b, g, r, alpha] in &source[line * width..][left..right] {
                        // The color of a transparent pixel is arbitrary.
                        let alpha = u32::from(alpha);
                        for (sum, channel) in sums.iter_mut().zip([b, g, r]) {
                            *sum += u32::from(channel) * alpha;
                        }
                        weight += alpha;
                    }
                }
                let [b, g, r] = sums.map(|sum| (sum / weight.max(1)) as u8);
                let count = (lines.len() * (right - left)) as u32;
                *dest = [b, g, r, (weight / count) as u8];
            }
        }
    });
    (small, columns)
}

/// Blurs BGRA pixels.
fn blur_pixels(source: &[u8], width: usize, blur: Blur) -> Vec<u8> {
    let mut image = source.to_vec();
    // Averaging needs premultiplied colors, but most artwork and every video is opaque.
    let opaque = image.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255);
    if !opaque {
        premultiply(&mut image);
    }
    let original = (blur.style == BlurStyle::Focus).then(|| image.clone());

    // Three box passes approximate a Gaussian with constant work per pixel.
    let sigma = blur.amount.min(24.0);
    let lower = ((4.0 * sigma * sigma + 1.0).sqrt().floor() as usize - 1) / 2;
    let upper_passes = ((3.0 * sigma * sigma - 3.0 * (lower * (lower + 1)) as f32)
        / (2 * (lower + 1)) as f32)
        .round() as usize;
    let along = |direction| blur.style != BlurStyle::Directional || blur.direction == direction;
    let mut scratch = vec![0; image.len()];
    for pass in 0..3 {
        let radius = lower + usize::from(pass < upper_passes);
        if radius == 0 {
            continue;
        }
        if along(Direction::Horizontal) {
            blur_rows(&image, &mut scratch, width, radius);
            std::mem::swap(&mut image, &mut scratch);
        }
        if along(Direction::Vertical) {
            blur_columns(&image, &mut scratch, width, radius);
            std::mem::swap(&mut image, &mut scratch);
        }
    }

    if let Some(original) = original {
        restore_center(&mut image, &original, width);
    }
    if !opaque {
        unpremultiply(&mut image);
    }
    if blur.style == BlurStyle::Frosted {
        in_bands(&mut image, width, |_, band| {
            for [color @ .., _] in band.as_chunks_mut::<4>().0 {
                let [b, g, r] = color.map(f32::from);
                let luma = 0.213 * r + 0.715 * g + 0.072 * b;
                for (channel, tint) in color.iter_mut().zip([30.0, 24.0, 18.0]) {
                    let saturated = luma + (f32::from(*channel) - luma) * 0.86;
                    *channel = ((saturated * 0.96 + 5.1) * 0.94 + tint * 0.06 + 0.5) as u8;
                }
            }
        });
    }
    image
}

/// Splits the rows between a few threads, because a blurred video needs every frame in time.
/// `work` gets its first row's number.
fn in_bands(pixels: &mut [u8], width: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    const THREADS: usize = 4;
    let rows = (pixels.len() / 4 / width).div_ceil(THREADS);
    let bands = Mutex::new(pixels.chunks_mut(rows * width * 4).enumerate());
    let next = || bands.lock().unwrap().next();
    let run = || {
        while let Some((index, band)) = next() {
            work(index * rows, band);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..THREADS {
            // This thread does the work of any that the system refuses to start.
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
    // A scope waits by parking, which can use up a wakeup meant for the calling thread.
    std::thread::current().unpark();
}

/// Mixes the sharp image back in, all of it in the middle and none towards the corners.
fn restore_center(image: &mut [u8], original: &[u8], width: usize) {
    let height = image.len() / 4 / width;
    in_bands(image, width, |first, band| {
        for (index, pixel) in band.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (index % width, first + index / width);
            let dx = (x as f32 + 0.5) * 2.0 / width as f32 - 1.0;
            let dy = (y as f32 + 0.5) * 2.0 / height as f32 - 1.0;
            let distance = ((dx * dx + dy * dy) / 2.0).sqrt();
            let blurred = ((distance - 0.12) / 0.73).clamp(0.0, 1.0);
            let sharp = &original[(y * width + x) * 4..][..4];
            for (channel, &sharp) in pixel.iter_mut().zip(sharp) {
                let sharp = f32::from(sharp);
                *channel = (sharp + (f32::from(*channel) - sharp) * blurred + 0.5) as u8;
            }
        }
    });
}

/// Divides window sums by a constant. A fixed-point product is far cheaper than a division.
fn average(radius: usize) -> impl Fn(u32) -> u8 {
    let divisor = (radius * 2 + 1) as u32;
    let scale = ((1 << 24) + divisor / 2) / divisor;
    move |sum| ((sum * scale + (1 << 23)) >> 24) as u8
}

/// Averages each pixel with its neighbors in the row. Edge pixels repeat outwards.
fn blur_rows(source: &[u8], dest: &mut [u8], width: usize, radius: usize) {
    let average = average(radius);
    in_bands(dest, width, |first, band| {
        let rows = source[first * width * 4..].chunks_exact(width * 4);
        for (source, dest) in rows.zip(band.chunks_exact_mut(width * 4)) {
            let source = source.as_chunks::<4>().0;
            let mut sums = [0; 4];
            for offset in 0..=2 * radius {
                let pixel = source[offset.saturating_sub(radius).min(width - 1)];
                for channel in 0..4 {
                    sums[channel] += u32::from(pixel[channel]);
                }
            }
            for (x, dest) in dest.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let add = source[(x + radius + 1).min(width - 1)];
                let remove = source[x.saturating_sub(radius)];
                for channel in 0..4 {
                    dest[channel] = average(sums[channel]);
                    sums[channel] += u32::from(add[channel]);
                    sums[channel] -= u32::from(remove[channel]);
                }
            }
        }
    });
}

/// Averages each pixel with its neighbors in the column. It keeps one sum per column and walks
/// row by row, because stepping down single columns misses the CPU cache on every pixel.
fn blur_columns(source: &[u8], dest: &mut [u8], width: usize, radius: usize) {
    let average = average(radius);
    let last = source.len() / 4 / width - 1;
    let row = |y: usize| &source[y.min(last) * width * 4..][..width * 4];
    in_bands(dest, width, |first, band| {
        let mut sums = vec![0; width * 4];
        for offset in 0..=2 * radius {
            for (sum, &value) in sums
                .iter_mut()
                .zip(row((first + offset).saturating_sub(radius)))
            {
                *sum += u32::from(value);
            }
        }
        for (index, dest) in band.chunks_exact_mut(width * 4).enumerate() {
            let y = first + index;
            let changes = row(y + radius + 1)
                .iter()
                .zip(row(y.saturating_sub(radius)));
            for ((dest, sum), (&add, &remove)) in dest.iter_mut().zip(&mut sums).zip(changes) {
                *dest = average(*sum);
                *sum = *sum + u32::from(add) - u32::from(remove);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};

    #[test]
    fn vivid_sample_wins_over_gray_and_transparent_pixels_are_ignored() {
        let mut sample = RgbaImage::from_pixel(64, 64, Rgba([120, 120, 120, 255]));
        for x in 0..8 {
            for y in 0..64 {
                sample.put_pixel(x, y, Rgba([255, 0, 0, 255]));
                sample.put_pixel(x + 8, y, Rgba([0, 0, 255, 95]));
            }
        }
        let theme = extract_theme(&sample).unwrap();
        assert_eq!(theme.accent, hsl(0.0, 88.0, 68.0, 1.0));
        assert!(extract_theme(&RgbaImage::new(64, 64)).is_none());
    }

    #[test]
    fn faintly_tinted_whites_and_blacks_count_as_gray() {
        let accent = |pixel: fn(u32) -> [u8; 3]| {
            let sample = RgbaImage::from_fn(64, 64, |x, _| {
                let [r, g, b] = pixel(x);
                Rgba([r, g, b, 255])
            });
            extract_theme(&sample).unwrap().accent
        };
        // Compression leaves noise like this on a black and white cover.
        let gray = accent(|x| if x < 32 { [255; 3] } else { [0; 3] });
        let noisy = accent(|x| if x < 32 { [247, 251, 247] } else { [3, 8, 3] });
        assert_eq!(gray.h, hsl(FALLBACK_HUE, 0.0, 0.0, 1.0).h);
        assert_eq!(noisy.h, gray.h);
        // A small splash of real color still wins.
        let splash = accent(|x| if x < 60 { [250; 3] } else { [210, 30, 40] });
        assert!(splash.h < 0.02 || splash.h > 0.95, "{splash:?}");
    }

    #[test]
    fn colors_hidden_under_transparent_pixels_stay_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lines");
        RgbaImage::from_fn(300, 300, |x, _| {
            if x % 10 == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([0, 255, 0, 0])
            }
        })
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
        let thumb = thumbnail(&path).unwrap();
        for [b, g, r, alpha] in thumb.as_bytes(0).unwrap().as_chunks::<4>().0 {
            assert!(*alpha == 0 || (b == g && r == g), "{b} {g} {r} {alpha}");
        }
        assert!(load(&path, Blur::default()).is_some());
    }

    #[test]
    fn text_stays_readable_whatever_the_artwork() {
        let contrast = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let mut themes = vec![Theme::default()];
        for hue in 0..24 {
            for (saturation, light) in [(100.0, 50.0), (100.0, 90.0), (40.0, 20.0), (0.0, 50.0)] {
                let color = gpui::Rgba::from(hsl(hue as f32 * 15.0, saturation, light, 1.0));
                let [r, g, b] = [color.r, color.g, color.b].map(|c| (c * 255.0) as u8);
                let sample = RgbaImage::from_pixel(64, 64, Rgba([r, g, b, 255]));
                themes.push(extract_theme(&sample).unwrap());
            }
        }
        for t in themes {
            for surface in [t.app, t.panel, t.raised] {
                assert!(contrast(t.text, surface) >= 12.0, "text {t:?}");
                assert!(contrast(t.dim, surface) >= 5.5, "dim {t:?}");
                assert!(contrast(t.faint, surface) >= 3.5, "faint {t:?}");
                assert!(contrast(t.bright, surface) >= 4.5, "bright {t:?}");
            }
            assert!(contrast(t.on_accent, t.accent) >= 4.0, "on_accent {t:?}");
        }
    }

    #[test]
    fn directional_blur_spreads_along_only_the_selected_axis() {
        let mut image = RgbaImage::from_pixel(17, 17, Rgba([0, 0, 0, 255]));
        image.put_pixel(8, 8, Rgba([255, 0, 0, 255]));
        let frame = render(image).unwrap();
        let blur = Blur {
            amount: 2.0,
            style: BlurStyle::Directional,
            direction: Direction::Horizontal,
            ..Blur::default()
        };
        let horizontal = blur_frame(&frame, blur).unwrap();
        let vertical = blur_frame(
            &frame,
            Blur {
                direction: Direction::Vertical,
                ..blur
            },
        )
        .unwrap();
        let red = |image: &RenderImage, x: usize, y: usize| {
            image.as_bytes(0).unwrap()[(y * 17 + x) * 4 + 2]
        };
        assert!(red(&horizontal, 7, 8) > 0);
        assert_eq!(red(&horizontal, 8, 7), 0);
        assert!(red(&vertical, 8, 7) > 0);
        assert_eq!(red(&vertical, 7, 8), 0);
        let amount = f32::NAN;
        assert!(blur_frame(&frame, Blur { amount, ..blur }).is_none());
    }

    #[test]
    fn blur_matches_a_plain_average_up_to_the_edges() {
        // Too few rows to share evenly between the threads.
        let (width, height, radius) = (7_usize, 11_usize, 3_i32);
        let source: Vec<u8> = (0..width * height * 4)
            .map(|i| (i * 7919 % 256) as u8)
            .collect();
        let expected = |dx: i32, dy: i32| -> Vec<u8> {
            (0..source.len())
                .map(|i| {
                    let (x, y) = ((i / 4 % width) as i32, (i / 4 / width) as i32);
                    let sum: u32 = (-radius..=radius)
                        .map(|offset| {
                            let x = (x + offset * dx).clamp(0, width as i32 - 1) as usize;
                            let y = (y + offset * dy).clamp(0, height as i32 - 1) as usize;
                            u32::from(source[(y * width + x) * 4 + i % 4])
                        })
                        .sum();
                    ((sum + radius as u32) / (2 * radius as u32 + 1)) as u8
                })
                .collect()
        };
        let mut dest = vec![0; source.len()];
        blur_rows(&source, &mut dest, width, radius as usize);
        assert_eq!(dest, expected(1, 0));
        blur_columns(&source, &mut dest, width, radius as usize);
        assert_eq!(dest, expected(0, 1));
    }

    #[test]
    fn glass_looks_the_same_at_every_resolution() {
        let amount = 40.0;
        // Black on the left and white on the right. Reads the color at a share of the width.
        let glass = |width: u32, height: u32| {
            let image = RgbaImage::from_fn(width, height, |x, _| {
                let light = if x < width / 2 { 0 } else { 255 };
                Rgba([light, light, light, 255])
            });
            let glass = glass_frame(&render(image).unwrap(), amount).unwrap();
            let columns = glass.size(0).width.0 as usize;
            assert!(columns <= width as usize / 8);
            move |at: f32| {
                let x = (at * columns as f32) as usize;
                i32::from(glass.as_bytes(0).unwrap()[x * 4])
            }
        };
        let (large, small) = (glass(1920, 1080), glass(960, 540));
        for at in [0.0, 0.4, 0.48, 0.52, 0.6, 0.99] {
            let (large, small) = (large(at), small(at));
            assert!((large - small).abs() < 24, "{large} and {small} at {at}");
        }
        assert!(large(0.0) == 0 && large(0.99) == 255);
        assert!(large(0.48) > 20 && large(0.52) < 235);
    }

    #[test]
    fn glass_keeps_flat_colors_and_ignores_transparent_ones() {
        let glass = |image: RgbaImage, amount| glass_frame(&render(image).unwrap(), amount);
        for (width, height) in [(1, 1), (1, 900), (900, 1), (1300, 701)] {
            let image = RgbaImage::from_fn(width, height, |x, y| {
                if (x + y) % 2 == 0 {
                    Rgba([200, 100, 0, 255])
                } else {
                    Rgba([0, 255, 0, 0])
                }
            });
            for amount in [1.0, 9.0, 64.0] {
                let glass = glass(image.clone(), amount).unwrap();
                for &[b, g, r, alpha] in glass.as_bytes(0).unwrap().as_chunks::<4>().0 {
                    let near = |a: u8, b: u8| a.abs_diff(b) <= 3;
                    let hidden = alpha == 0;
                    assert!(hidden || (near(b, 0) && near(g, 100) && near(r, 200)));
                }
            }
        }
        for amount in [0.0, -1.0, f32::NAN] {
            assert!(glass(RgbaImage::new(40, 30), amount).is_none());
        }
    }

    #[test]
    fn every_blur_keeps_flat_colors_and_survives_tiny_images() {
        for &(style, _) in BlurStyle::ALL {
            for (width, height) in [(1, 1), (1, 9), (9, 1), (40, 30)] {
                let blur = Blur {
                    amount: 24.0,
                    style,
                    ..Blur::default()
                };
                let flat = RgbaImage::from_pixel(width, height, Rgba([200, 100, 0, 255]));
                let Some(blurred) = blur_frame(&render(flat).unwrap(), blur) else {
                    assert_eq!(style, BlurStyle::None);
                    continue;
                };
                let pixels = blurred.as_bytes(0).unwrap().as_chunks::<4>().0;
                assert_eq!(pixels.len(), (width * height) as usize);
                if style != BlurStyle::Frosted {
                    assert!(pixels.iter().all(|&pixel| pixel == [0, 100, 200, 255]));
                }
            }
        }
    }

    #[test]
    fn blurring_does_not_swallow_a_wakeup() {
        // The video worker parks after each frame and is unparked for the next one or to stop.
        let image = render(RgbaImage::from_pixel(640, 640, Rgba([9, 9, 9, 255]))).unwrap();
        let blur = Blur {
            amount: 24.0,
            style: BlurStyle::Classic,
            ..Blur::default()
        };
        std::thread::current().unpark();
        blur_frame(&image, blur).unwrap();
        let start = std::time::Instant::now();
        std::thread::park_timeout(Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn broken_and_oversized_images_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover");
        let save = |width, height| {
            RgbaImage::from_pixel(width, height, Rgba([9, 9, 200, 255]))
                .save_with_format(&path, ImageFormat::Png)
                .unwrap();
        };
        save(8193, 1);
        assert!(load(&path, Blur::default()).is_none());
        save(8192, 1);
        let (Picture { image, .. }, _) = load(&path, Blur::default()).unwrap();
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (1920, 1));
        assert!(thumbnail(&path).is_some());
        save(300, 300);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(load(&path, Blur::default()).is_none());
        std::fs::write(&path, []).unwrap();
        assert!(thumbnail(&path).is_none());
        assert!(thumbnail(dir.path()).is_none());
    }

    #[test]
    fn extensionless_artwork_loads_with_a_bounded_thumbnail_and_unfiltered_palette() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hashed");
        RgbaImage::from_pixel(240, 120, Rgba([20, 200, 50, 255]))
            .save_with_format(&path, ImageFormat::Png)
            .unwrap();
        let thumb = thumbnail(&path).unwrap();
        assert_eq!((thumb.size(0).width.0, thumb.size(0).height.0), (96, 96));
        let (plain, first) = load(&path, Blur::default()).unwrap();
        let blur = Blur {
            amount: 4.0,
            style: BlurStyle::Frosted,
            ..Blur::default()
        };
        let (frosted, second) = load(&path, blur).unwrap();
        assert_eq!(first, second);
        assert_ne!(plain.image.as_bytes(0), frosted.image.as_bytes(0));
        assert!(plain.glass.is_none());
        std::fs::write(&path, b"invalid image").unwrap();
        assert!(thumbnail(&path).is_none());
    }
}
