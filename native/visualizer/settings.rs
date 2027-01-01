use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    #[default]
    Circle,
    Ring,
    Line,
    #[serde(alias = "line-ripple")]
    WireLine,
    RippleLine,
}

impl Style {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Circle, "Circle bars"),
        (Self::Ring, "Ripple ring"),
        (Self::Line, "Line bars"),
        (Self::WireLine, "Wire line"),
        (Self::RippleLine, "Ripple line"),
    ];

    /// Lines run along an edge or axis. The other styles wrap around a center.
    pub fn is_line(self) -> bool {
        matches!(self, Self::Line | Self::WireLine | Self::RippleLine)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Spectrum,
    Waveform,
    Energy,
}

impl Mode {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Spectrum, "Spectrum"),
        (Self::Waveform, "Waveform"),
        (Self::Energy, "Loudness"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinePosition {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
    MiddleHorizontal,
    MiddleVertical,
}

impl LinePosition {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Bottom, "Bottom"),
        (Self::Top, "Top"),
        (Self::Left, "Left"),
        (Self::Right, "Right"),
        (Self::MiddleHorizontal, "Middle horizontal"),
        (Self::MiddleVertical, "Middle vertical"),
    ];

    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::MiddleVertical)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrequencyScale {
    #[default]
    Log,
    Linear,
}

impl FrequencyScale {
    pub const ALL: &[(Self, &str)] = &[(Self::Log, "Logarithmic"), (Self::Linear, "Linear")];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorMode {
    #[default]
    Theme,
    Custom,
}

impl ColorMode {
    pub const ALL: &[(Self, &str)] = &[(Self::Theme, "Theme"), (Self::Custom, "Custom")];
}

pub const FFT_SIZES: &[(usize, &str)] = &[
    (256, "256"),
    (512, "512"),
    (1024, "1024"),
    (2048, "2048"),
    (4096, "4096"),
    (8192, "8192"),
];
/// Zero follows the display.
pub const FRAME_RATES: &[(usize, &str)] = &[(0, "Display"), (30, "30 FPS"), (60, "60 FPS")];
pub const RESOLUTIONS: &[(usize, &str)] = &[(50, "50%"), (75, "75%"), (100, "100%")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrequencyRange {
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub style: Style,
    pub mode: Mode,
    pub line_position: LinePosition,
    pub frequency_scale: FrequencyScale,
    pub color_mode: ColorMode,
    pub line_padding: f32,
    pub responsiveness_ms: f32,
    pub bar_width: f32,
    pub bar_length: f32,
    pub gap: f32,
    pub center_offset: f32,
    pub radius: f32,
    pub line_thickness: f32,
    pub position_x: f32,
    pub position_y: f32,
    pub scale: f32,
    pub rotation_speed: f32,
    pub rotation: f32,
    pub sensitivity: f32,
    pub boom: f32,
    pub bass_impact: f32,
    pub beat_impact: f32,
    /// How strongly a map shows, by its notes, its parts and its cymbals.
    pub note_impact: f32,
    pub section_impact: f32,
    pub shockwaves: f32,
    pub glow: f32,
    pub opacity: f32,
    pub fft_size: usize,
    pub max_fps: usize,
    pub resolution: usize,
    pub bar_count: usize,
    pub enabled: bool,
    pub mirror: bool,
    pub reverse: bool,
    /// Takes the beats, notes and highlights from the map of the song.
    pub follow_map: bool,
    pub respect_reduced_motion: bool,
    pub color1: String,
    pub color2: String,
    pub frequency_ranges: Vec<FrequencyRange>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::default(),
            mode: Mode::default(),
            line_position: LinePosition::default(),
            frequency_scale: FrequencyScale::default(),
            color_mode: ColorMode::default(),
            line_padding: 0.0,
            responsiveness_ms: 80.0,
            bar_width: 75.0,
            bar_length: 20.0,
            gap: 2.0,
            center_offset: 0.0,
            radius: 25.0,
            line_thickness: 2.0,
            position_x: 50.0,
            position_y: 50.0,
            scale: 100.0,
            rotation_speed: 0.0,
            // Starts a circle's spectrum at the bottom, so its mirrored halves stand side by side.
            rotation: 90.0,
            sensitivity: 1.5,
            boom: 25.0,
            bass_impact: 50.0,
            beat_impact: 40.0,
            note_impact: 60.0,
            section_impact: 60.0,
            shockwaves: 50.0,
            glow: 25.0,
            opacity: 85.0,
            fft_size: 2048,
            max_fps: 60,
            resolution: 100,
            bar_count: 64,
            enabled: true,
            mirror: true,
            reverse: false,
            follow_map: true,
            respect_reduced_motion: true,
            color1: "#ff66aa".into(),
            color2: "#aa88ff".into(),
            frequency_ranges: vec![FrequencyRange {
                min: 30.0,
                max: 16000.0,
            }],
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        fn bounded(value: &mut f32, min: f32, max: f32, default: f32) {
            *value = if value.is_finite() {
                value.clamp(min, max)
            } else {
                default
            };
        }
        bounded(&mut self.line_padding, 0.0, 40.0, defaults.line_padding);
        bounded(
            &mut self.responsiveness_ms,
            0.0,
            1000.0,
            defaults.responsiveness_ms,
        );
        bounded(&mut self.bar_width, 10.0, 100.0, defaults.bar_width);
        bounded(&mut self.bar_length, 0.0, 100.0, defaults.bar_length);
        bounded(&mut self.gap, 0.0, 40.0, defaults.gap);
        bounded(&mut self.center_offset, 0.0, 100.0, defaults.center_offset);
        bounded(&mut self.radius, 1.0, 45.0, defaults.radius);
        bounded(&mut self.line_thickness, 0.5, 12.0, defaults.line_thickness);
        bounded(&mut self.position_x, 0.0, 100.0, defaults.position_x);
        bounded(&mut self.position_y, 0.0, 100.0, defaults.position_y);
        bounded(&mut self.scale, 25.0, 150.0, defaults.scale);
        bounded(
            &mut self.rotation_speed,
            -180.0,
            180.0,
            defaults.rotation_speed,
        );
        bounded(&mut self.rotation, 0.0, 360.0, defaults.rotation);
        bounded(&mut self.sensitivity, 0.1, 15.0, defaults.sensitivity);
        bounded(&mut self.boom, 0.0, 100.0, defaults.boom);
        bounded(&mut self.bass_impact, 0.0, 100.0, defaults.bass_impact);
        bounded(&mut self.beat_impact, 0.0, 100.0, defaults.beat_impact);
        bounded(&mut self.note_impact, 0.0, 100.0, defaults.note_impact);
        bounded(
            &mut self.section_impact,
            0.0,
            100.0,
            defaults.section_impact,
        );
        bounded(&mut self.shockwaves, 0.0, 100.0, defaults.shockwaves);
        bounded(&mut self.glow, 0.0, 100.0, defaults.glow);
        bounded(&mut self.opacity, 0.0, 100.0, defaults.opacity);
        for (value, choices, default) in [
            (&mut self.fft_size, FFT_SIZES, defaults.fft_size),
            (&mut self.max_fps, FRAME_RATES, defaults.max_fps),
            (&mut self.resolution, RESOLUTIONS, defaults.resolution),
        ] {
            if !choices.iter().any(|(choice, _)| choice == value) {
                *value = default;
            }
        }
        self.bar_count = self.bar_count.clamp(8, 256);
        self.frequency_ranges.retain_mut(|range| {
            if !range.min.is_finite() || !range.max.is_finite() {
                return false;
            }
            range.min = range.min.clamp(20.0, 22050.0);
            range.max = range.max.clamp(20.0, 22050.0);
            // The sliders keep the ends of a range this far apart.
            range.max - range.min >= 1.0
        });
        self.frequency_ranges
            .sort_by(|a, b| a.min.total_cmp(&b.min));
        // There is never a bar for more ranges than this.
        self.frequency_ranges.truncate(256);
        if self.frequency_ranges.is_empty() {
            self.frequency_ranges = defaults.frequency_ranges;
        }
        for (color, fallback) in [
            (&mut self.color1, defaults.color1),
            (&mut self.color2, defaults.color2),
        ] {
            if super::parse_color(color).is_some() {
                color.make_ascii_lowercase();
            } else {
                *color = fallback;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partial_settings_use_defaults_and_serialize_as_camel_case() {
        let settings: Settings = serde_json::from_value(
            json!({"positionX": 12, "barCount": 16, "style": "line-ripple"}),
        )
        .unwrap();
        let defaults = Settings::default();
        assert_eq!(settings.position_x, 12.0);
        assert_eq!(settings.fft_size, defaults.fft_size);
        let encoded = serde_json::to_value(settings).unwrap();
        assert_eq!(encoded["barCount"], 16);
        // Earlier versions called this style line-ripple.
        assert_eq!(encoded["style"], "wire-line");
        assert!(encoded.get("position_x").is_none());
    }

    #[test]
    fn sanitizes_ranges_numbers_choices_and_colors() {
        let mut settings = Settings {
            bar_count: usize::MAX,
            fft_size: 1,
            scale: f32::NAN,
            color1: "#FF66AA".into(),
            color2: "#abc".into(),
            frequency_ranges: vec![
                FrequencyRange {
                    min: 600.0,
                    max: 30000.0,
                },
                FrequencyRange {
                    min: 1.0,
                    max: 100.0,
                },
                FrequencyRange {
                    min: 200.0,
                    max: 100.0,
                },
                FrequencyRange {
                    min: 300.0,
                    max: 300.5,
                },
            ],
            ..Settings::default()
        };
        settings.sanitize();
        let defaults = Settings::default();
        assert_eq!(settings.bar_count, 256);
        assert_eq!(settings.fft_size, defaults.fft_size);
        assert_eq!(settings.scale, defaults.scale);
        assert_eq!(settings.color1, defaults.color1);
        assert_eq!(settings.color2, defaults.color2);
        assert_eq!(
            settings.frequency_ranges,
            [
                FrequencyRange {
                    min: 20.0,
                    max: 100.0
                },
                FrequencyRange {
                    min: 600.0,
                    max: 22050.0
                },
            ]
        );
    }
}
