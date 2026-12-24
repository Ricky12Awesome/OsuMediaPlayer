use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
    time::Duration,
};

use gpui::{Hsla, ImageFrame, RenderImage, rgb, rgba};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, imageops};

#[derive(Clone, Copy)]
pub struct Theme {
    pub accent: Hsla,
    pub bright: Hsla,
    pub pale: Hsla,
    pub text: Hsla,
    pub deep: Hsla,
    pub scrollbar: Hsla,
    pub selection: Hsla,
    pub app: Hsla,
    pub list: Hsla,
    pub transport: Hsla,
    pub subtle: Hsla,
    pub option: Hsla,
    pub muted: Hsla,
    pub row: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub border: Hsla,
    pub range: Hsla,
    pub art_start: Hsla,
    pub art_end: Hsla,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            accent: rgb(0xff66aa).into(),
            bright: rgb(0xff85bb).into(),
            pale: rgb(0xffb3d5).into(),
            text: rgb(0xffd0e5).into(),
            deep: rgb(0x15101c).into(),
            scrollbar: rgb(0x49414f).into(),
            selection: rgba(0xff66aa66).into(),
            app: rgb(0x15131c).into(),
            list: rgba(0x1d1925f7).into(),
            transport: rgb(0x211b29).into(),
            subtle: rgb(0x221e2b).into(),
            option: rgb(0x28232f).into(),
            muted: rgb(0x2a2032).into(),
            row: rgba(0x211c280a).into(),
            hover: rgb(0x27202f).into(),
            selected: rgb(0x2b2235).into(),
            border: rgba(0xffffff0d).into(),
            range: rgb(0x44364d).into(),
            art_start: rgb(0x644b78).into(),
            art_end: rgb(0x31283a).into(),
        }
    }
}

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
    DynamicImage::from_decoder(decoder).ok()
}

fn render(image: RgbaImage) -> Option<Arc<RenderImage>> {
    let frame = ImageFrame::from_rgba(image, Duration::ZERO).ok()?;
    Some(Arc::new(RenderImage::from_frames([frame])))
}

// These two small textures are shared by every song and never change with the viewport.
pub fn backdrop() -> Arc<RenderImage> {
    static IMAGE: std::sync::OnceLock<Arc<RenderImage>> = std::sync::OnceLock::new();
    IMAGE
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
        .clone()
}

pub fn grain() -> Arc<RenderImage> {
    static IMAGE: std::sync::OnceLock<Arc<RenderImage>> = std::sync::OnceLock::new();
    IMAGE
        .get_or_init(|| {
            render(RgbaImage::from_fn(250, 250, |x, y| {
                image::Rgba(if x % 5 == 2 && y % 5 == 2 {
                    [255, 255, 255, 17]
                } else {
                    [0; 4]
                })
            }))
            .unwrap()
        })
        .clone()
}

pub fn load(
    path: &Path,
    blur: f32,
    style: &str,
    direction: &str,
) -> Option<(Arc<RenderImage>, Theme)> {
    let image = decode(path)?;
    let sample = image
        .resize_exact(64, 64, imageops::FilterType::Triangle)
        .into_rgba8();
    let theme = extract_theme(&sample).unwrap_or_default();
    let image = if image.width().max(image.height()) > 1920 {
        image.resize(1920, 1920, imageops::FilterType::Triangle)
    } else {
        image
    };
    let image = image.into_rgba8();
    let image = apply_blur(image, blur, style, direction);
    Some((render(image)?, theme))
}

pub fn thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    let image = decode(path)?.thumbnail(108, 108).into_rgba8();
    render(image)
}

/// Processes the first frame. Returns None when the caller can retain its original frame.
pub fn blur_frame(
    image: &RenderImage,
    blur: f32,
    style: &str,
    direction: &str,
) -> Option<Arc<RenderImage>> {
    if !blur_enabled(blur, style) {
        return None;
    }
    let size = image.size(0);
    let (width, height) = (
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
    );
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 8_300_000 {
        return None;
    }
    let mut pixels = image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let rgba = RgbaImage::from_raw(width, height, pixels)?;
    let mut frame = apply_blur(rgba, blur, style, direction);
    for pixel in frame.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let (width, height) = frame.dimensions();
    let frame =
        ImageFrame::from_bgra(width, height, frame.into_raw(), image.frame_duration(0)).ok()?;
    Some(Arc::new(RenderImage::from_frames([frame])))
}

#[derive(Default)]
struct Bucket {
    rgb: [f32; 3],
    count: usize,
}

const FALLBACK_HUE: f32 = 280.0;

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
    let saturation = delta / (1.0 - (2.0 * light - 1.0).abs());
    [
        (hue * 60.0).rem_euclid(360.0),
        saturation * 100.0,
        light * 100.0,
    ]
}

fn extract_theme(sample: &RgbaImage) -> Option<Theme> {
    // Preserve first occurrence so equal bucket scores resolve like the renderer's stable sort.
    let mut buckets: [Bucket; 25] = std::array::from_fn(|_| Bucket::default());
    let mut occupied = Vec::with_capacity(buckets.len());
    let mut total = [0.0; 3];
    let mut count = 0;
    for pixel in sample.pixels().filter(|pixel| pixel[3] >= 96) {
        let color = [pixel[0], pixel[1], pixel[2]]
            .map(|value| ((f32::from(value) / 16.0).round() * 16.0).min(255.0) / 255.0);
        let [hue, saturation, _] = to_hsl(color);
        let key = if saturation < 10.0 {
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

    let hue = if saturation >= 12.0 {
        primary_hue
    } else {
        FALLBACK_HUE
    };
    let secondary_hue = if secondary_saturation >= 12.0 {
        secondary_hue
    } else {
        (hue + 42.0) % 360.0
    };
    let surface_saturation = (saturation.max(24.0) * 0.42).clamp(12.0, 36.0);
    let accent_saturation = (saturation.max(48.0) + 12.0).clamp(58.0, 88.0);
    let surface = |light, alpha| hsl(hue, surface_saturation, light, alpha);
    Some(Theme {
        accent: hsl(
            hue,
            accent_saturation,
            (light * 0.34 + 51.0).clamp(57.0, 68.0),
            1.0,
        ),
        bright: hsl(hue, accent_saturation, 74.0, 1.0),
        pale: hsl(hue, (accent_saturation - 4.0).clamp(54.0, 82.0), 82.0, 1.0),
        text: hsl(hue, (accent_saturation - 12.).clamp(45., 76.), 79., 1.),
        deep: surface(7.5, 1.),
        scrollbar: hsl(hue, surface_saturation + 8., 31., 1.),
        selection: hsl(hue, accent_saturation, 62., 0.4),
        app: surface(7.0, 1.0),
        list: surface(10.0, 0.97),
        transport: surface(11.0, 1.0),
        subtle: surface(13.0, 1.0),
        option: surface(16.0, 1.0),
        muted: surface(18.0, 1.0),
        row: surface(11.0, 0.5),
        hover: surface(16.0, 1.0),
        selected: surface(19.0, 1.0),
        border: hsl(hue, surface_saturation + 10.0, 70.0, 0.13),
        range: hsl(hue, surface_saturation + 8.0, 27.0, 1.0),
        art_start: hsl(hue, accent_saturation, 35.0, 1.0),
        art_end: hsl(secondary_hue, secondary_saturation.max(32.0), 20.0, 1.0),
    })
}

fn hsl(hue: f32, saturation: f32, light: f32, alpha: f32) -> Hsla {
    Hsla {
        h: hue.round() / 360.0,
        s: saturation.round() / 100.0,
        l: light.round() / 100.0,
        a: alpha,
    }
}

fn blur_enabled(blur: f32, style: &str) -> bool {
    blur.is_finite()
        && blur > 0.0
        && matches!(style, "classic" | "directional" | "frosted" | "focus")
}

fn apply_blur(mut image: RgbaImage, blur: f32, style: &str, direction: &str) -> RgbaImage {
    if !blur_enabled(blur, style) {
        return image;
    }
    let (width, height) = image.dimensions();
    let original = (style == "focus").then(|| image.clone());
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }

    // Three box passes approximate a Gaussian with constant work per pixel.
    let sigma = blur.min(24.0);
    let lower = ((4.0 * sigma * sigma + 1.0).sqrt().floor() as usize - 1) / 2;
    let upper_passes = ((3.0 * sigma * sigma - 3.0 * (lower * (lower + 1)) as f32)
        / (2 * (lower + 1)) as f32)
        .round() as usize;
    let mut scratch = RgbaImage::new(width, height);
    for pass in 0..3 {
        let radius = lower + usize::from(pass < upper_passes);
        if radius == 0 {
            continue;
        }
        for horizontal in [true, false] {
            if style != "directional" || horizontal == (direction == "horizontal") {
                box_pass(&image, &mut scratch, radius, horizontal);
                std::mem::swap(&mut image, &mut scratch);
            }
        }
    }
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let alpha = u32::from(pixel[3]);
        if let Some(alpha) = std::num::NonZeroU32::new(alpha) {
            for channel in &mut pixel.0[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha.get() / 2) / alpha).min(255) as u8;
            }
        }
        if style == "frosted" {
            let [r, g, b, _] = pixel.0.map(f32::from);
            let luma = 0.213 * r + 0.715 * g + 0.072 * b;
            for (channel, tint) in pixel.0[..3].iter_mut().zip([18.0, 24.0, 30.0]) {
                let saturated = luma + (f32::from(*channel) - luma) * 0.86;
                *channel = ((saturated * 0.96 + 5.1) * 0.94 + tint * 0.06).round() as u8;
            }
        }
        if let Some(original) = &original {
            let dx = (x as f32 + 0.5) * 2.0 / width as f32 - 1.0;
            let dy = (y as f32 + 0.5) * 2.0 / height as f32 - 1.0;
            let mix = ((dx.hypot(dy) / 2.0_f32.sqrt() - 0.12) / 0.73).clamp(0.0, 1.0);
            let source = original.get_pixel(x, y);
            let original_weight = f32::from(source[3]) * (1.0 - mix);
            let blur_weight = alpha as f32 * mix;
            let combined_alpha = original_weight + blur_weight;
            for channel in 0..3 {
                pixel[channel] = if combined_alpha > 0.0 {
                    ((f32::from(source[channel]) * original_weight
                        + f32::from(pixel[channel]) * blur_weight)
                        / combined_alpha)
                        .round() as u8
                } else {
                    0
                };
            }
            pixel[3] = combined_alpha.round() as u8;
        }
    }
    image
}

fn box_pass(source: &RgbaImage, dest: &mut RgbaImage, radius: usize, horizontal: bool) {
    let (width, height) = (source.width() as usize, source.height() as usize);
    let (length, lines, stride, line_stride) = if horizontal {
        (width, height, 4, width * 4)
    } else {
        (height, width, width * 4, 4)
    };
    let divisor = (radius * 2 + 1) as u32;
    let source = source.as_raw();
    let dest: &mut [u8] = dest.as_mut();
    for line in 0..lines {
        let start = line * line_stride;
        let mut sums = [0; 4];
        for offset in 0..=2 * radius {
            let index = start + offset.saturating_sub(radius).min(length - 1) * stride;
            for channel in 0..4 {
                sums[channel] += u32::from(source[index + channel]);
            }
        }
        for position in 0..length {
            let out = start + position * stride;
            let remove = start + position.saturating_sub(radius) * stride;
            let add = start + (position + radius + 1).min(length - 1) * stride;
            for channel in 0..4 {
                dest[out + channel] = ((sums[channel] + divisor / 2) / divisor) as u8;
                sums[channel] += u32::from(source[add + channel]);
                sums[channel] -= u32::from(source[remove + channel]);
            }
        }
    }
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
        assert_eq!(theme.list.a, 0.97);
        assert!(extract_theme(&RgbaImage::new(64, 64)).is_none());
    }

    #[test]
    fn directional_blur_spreads_along_only_the_selected_axis() {
        let mut image = RgbaImage::from_pixel(17, 17, Rgba([0, 0, 0, 255]));
        image.put_pixel(8, 8, Rgba([255, 0, 0, 255]));
        let frame = render(image).unwrap();
        let horizontal = blur_frame(&frame, 2.0, "directional", "horizontal").unwrap();
        let vertical = blur_frame(&frame, 2.0, "directional", "vertical").unwrap();
        let red = |image: &RenderImage, x: usize, y: usize| {
            image.as_bytes(0).unwrap()[(y * 17 + x) * 4 + 2]
        };
        assert!(red(&horizontal, 7, 8) > 0);
        assert_eq!(red(&horizontal, 8, 7), 0);
        assert!(red(&vertical, 8, 7) > 0);
        assert_eq!(red(&vertical, 7, 8), 0);
        assert!(blur_frame(&frame, f32::NAN, "classic", "horizontal").is_none());
    }

    #[test]
    fn extensionless_artwork_loads_with_a_bounded_thumbnail_and_unfiltered_palette() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hashed");
        RgbaImage::from_pixel(240, 120, Rgba([20, 200, 50, 255]))
            .save_with_format(&path, ImageFormat::Png)
            .unwrap();
        let thumb = thumbnail(&path).unwrap();
        assert_eq!((thumb.size(0).width.0, thumb.size(0).height.0), (108, 54));
        let (plain, first) = load(&path, 4.0, "none", "horizontal").unwrap();
        let (frosted, second) = load(&path, 4.0, "frosted", "horizontal").unwrap();
        assert_eq!(first.accent, second.accent);
        assert_ne!(plain.as_bytes(0), frosted.as_bytes(0));
        std::fs::write(&path, b"invalid image").unwrap();
        assert!(thumbnail(&path).is_none());
    }
}
