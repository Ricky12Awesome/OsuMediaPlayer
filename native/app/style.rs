//! The visual vocabulary every screen shares. Colors come from the theme.
use super::*;

pub(super) const FONT: &str = "Nunito Sans 12pt ExtraLight 12pt";
pub(super) const MONO: &str = if cfg!(target_os = "windows") {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};

/// The theme of the frame being drawn.
pub(super) fn theme(cx: &App) -> Theme {
    cx.try_global().copied().unwrap_or_default()
}

/// A length in design pixels, which scale with the interface zoom.
pub(super) fn r(n: f32) -> Rems {
    rems(n / 16.)
}
pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}

/// The type scale. Body text is the default, so only the other sizes have a name.
pub(super) trait TypeScale: Styled {
    fn body(self) -> Self {
        self.text_size(r(14.)).line_height(r(20.))
    }
    fn small(self) -> Self {
        self.text_size(r(12.5)).line_height(r(17.))
    }
    fn title(self) -> Self {
        self.text_size(r(15.))
            .line_height(r(21.))
            .font_weight(FontWeight::BOLD)
    }
    fn heading(self) -> Self {
        self.text_size(r(19.))
            .line_height(r(26.))
            .font_weight(FontWeight::EXTRA_BOLD)
    }
}
impl<T: Styled> TypeScale for T {}

pub(super) fn gradient(angle: f32, a: Hsla, b: Hsla) -> Background {
    linear_gradient(angle, linear_color_stop(a, 0.), linear_color_stop(b, 1.))
}
/// A soft shadow under anything that floats above the player.
pub(super) fn floating() -> Vec<BoxShadow> {
    vec![BoxShadow {
        inset: false,
        color: black().opacity(0.45),
        offset: point(px(0.), px(12.)),
        blur_radius: px(32.),
        spread_radius: px(0.),
    }]
}
pub(super) fn fade(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(|t| 1. - (1. - t) * (1. - t))
}

pub(super) fn duration(seconds: f64) -> String {
    let sec = seconds.round().max(0.) as u64;
    let (hours, minutes, sec) = (sec / 3600, sec / 60 % 60, sec % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{sec:02}")
    } else {
        format!("{minutes}:{sec:02}")
    }
}
pub(super) fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(ch);
    }
    text
}
pub(super) fn label_of<T: PartialEq>(options: &[(T, &'static str)], value: T) -> &'static str {
    options
        .iter()
        .find(|(option, _)| *option == value)
        .map_or("", |(_, label)| label)
}

#[cfg(test)]
mod tests {
    use super::{count, duration};
    use core::prelude::v1::test;

    #[test]
    fn long_songs_and_large_libraries_stay_readable() {
        assert_eq!(
            [0., 59.6, 600., 3599., 3661.].map(duration),
            ["0:00", "1:00", "10:00", "59:59", "1:01:01"]
        );
        assert_eq!(
            [0, 999, 1000, 1234567].map(count),
            ["0", "999", "1,000", "1,234,567"]
        );
    }
}
