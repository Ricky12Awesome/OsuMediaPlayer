use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
    time::Duration,
};

use gpui::{Hsla, ImageFrame, RenderImage};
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
}

impl Blur {
    fn enabled(self) -> bool {
        self.style != BlurStyle::None && self.amount.is_finite() && self.amount > 0.0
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

/// Fills the stage for songs without artwork.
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

pub fn load(path: &Path, blur: Blur) -> Option<(Arc<RenderImage>, Theme)> {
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
    let image = apply_blur(image, blur);
    Some((render(image)?, theme))
}

pub fn thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    let image = decode(path)?.thumbnail(108, 108).into_rgba8();
    render(image)
}

/// Processes the first frame. Returns None when the caller can retain its original frame.
pub fn blur_frame(image: &RenderImage, blur: Blur) -> Option<Arc<RenderImage>> {
    if !blur.enabled() {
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
    let mut frame = apply_blur(rgba, blur);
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
    // Keep buckets in first-occurrence order so the stable sort below resolves equal scores.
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

fn apply_blur(mut image: RgbaImage, blur: Blur) -> RgbaImage {
    if !blur.enabled() {
        return image;
    }
    let Blur {
        amount,
        style,
        direction,
    } = blur;
    let (width, height) = image.dimensions();
    let original = (style == BlurStyle::Focus).then(|| image.clone());
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }

    // Three box passes approximate a Gaussian with constant work per pixel.
    let sigma = amount.min(24.0);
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
            if style != BlurStyle::Directional || horizontal == (direction == Direction::Horizontal)
            {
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
        if style == BlurStyle::Frosted {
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
        assert!(extract_theme(&RgbaImage::new(64, 64)).is_none());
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
    fn extensionless_artwork_loads_with_a_bounded_thumbnail_and_unfiltered_palette() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hashed");
        RgbaImage::from_pixel(240, 120, Rgba([20, 200, 50, 255]))
            .save_with_format(&path, ImageFormat::Png)
            .unwrap();
        let thumb = thumbnail(&path).unwrap();
        assert_eq!((thumb.size(0).width.0, thumb.size(0).height.0), (108, 54));
        let (plain, first) = load(&path, Blur::default()).unwrap();
        let blur = Blur {
            amount: 4.0,
            style: BlurStyle::Frosted,
            ..Blur::default()
        };
        let (frosted, second) = load(&path, blur).unwrap();
        assert_eq!(first, second);
        assert_ne!(plain.as_bytes(0), frosted.as_bytes(0));
        std::fs::write(&path, b"invalid image").unwrap();
        assert!(thumbnail(&path).is_none());
    }
}
