use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrequencyRange {
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub style: String,
    pub mode: String,
    pub line_position: String,
    pub frequency_scale: String,
    pub color_mode: String,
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
    pub glow: f32,
    pub opacity: f32,
    pub fft_size: usize,
    pub max_fps: usize,
    pub resolution: usize,
    pub bar_count: usize,
    pub enabled: bool,
    pub mirror: bool,
    pub reverse: bool,
    pub respect_reduced_motion: bool,
    pub color1: String,
    pub color2: String,
    pub frequency_ranges: Vec<FrequencyRange>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: "circle".into(),
            mode: "spectrum".into(),
            line_position: "bottom".into(),
            frequency_scale: "log".into(),
            color_mode: "theme".into(),
            line_padding: 0.0,
            responsiveness_ms: 80.0,
            bar_width: 75.0,
            bar_length: 20.0,
            gap: 2.0,
            center_offset: 50.0,
            radius: 25.0,
            line_thickness: 2.0,
            position_x: 50.0,
            position_y: 50.0,
            scale: 100.0,
            rotation_speed: 0.0,
            rotation: 0.0,
            sensitivity: 1.5,
            boom: 25.0,
            bass_impact: 50.0,
            beat_impact: 40.0,
            glow: 25.0,
            opacity: 85.0,
            fft_size: 2048,
            max_fps: 60,
            resolution: 100,
            bar_count: 64,
            enabled: true,
            mirror: false,
            reverse: false,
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
        if self.style == "line-ripple" {
            self.style = "wire-line".into();
        }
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
        bounded(&mut self.glow, 0.0, 100.0, defaults.glow);
        bounded(&mut self.opacity, 0.0, 100.0, defaults.opacity);
        if !matches!(
            self.style.as_str(),
            "circle" | "ring" | "line" | "wire-line" | "ripple-line"
        ) {
            self.style = defaults.style;
        }
        if !matches!(self.mode.as_str(), "spectrum" | "waveform" | "energy") {
            self.mode = defaults.mode;
        }
        if !matches!(
            self.line_position.as_str(),
            "bottom" | "top" | "left" | "right" | "middle-horizontal" | "middle-vertical"
        ) {
            self.line_position = defaults.line_position;
        }
        if !matches!(self.frequency_scale.as_str(), "log" | "linear") {
            self.frequency_scale = defaults.frequency_scale;
        }
        if !matches!(self.color_mode.as_str(), "theme" | "custom") {
            self.color_mode = defaults.color_mode;
        }
        if !matches!(self.fft_size, 256 | 512 | 1024 | 2048 | 4096 | 8192) {
            self.fft_size = defaults.fft_size;
        }
        if !matches!(self.max_fps, 0 | 30 | 60) {
            self.max_fps = defaults.max_fps;
        }
        if !matches!(self.resolution, 50 | 75 | 100) {
            self.resolution = defaults.resolution;
        }
        self.bar_count = self.bar_count.clamp(8, 256);
        self.frequency_ranges.retain_mut(|range| {
            if !range.min.is_finite() || !range.max.is_finite() {
                return false;
            }
            range.min = range.min.clamp(20.0, 22050.0);
            range.max = range.max.clamp(20.0, 22050.0);
            range.min < range.max
        });
        self.frequency_ranges
            .sort_by(|a, b| a.min.total_cmp(&b.min));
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
        let settings: Settings =
            serde_json::from_value(json!({"positionX": 12, "barCount": 16})).unwrap();
        let defaults = Settings::default();
        assert_eq!(settings.position_x, 12.0);
        assert_eq!(settings.fft_size, defaults.fft_size);
        let encoded = serde_json::to_value(settings).unwrap();
        assert_eq!(encoded["barCount"], 16);
        assert!(encoded.get("position_x").is_none());
    }

    #[test]
    fn sanitizes_ranges_numbers_choices_and_colors() {
        let mut settings = Settings {
            style: "line-ripple".into(),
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
            ],
            ..Settings::default()
        };
        settings.sanitize();
        let defaults = Settings::default();
        assert_eq!(settings.bar_count, 256);
        assert_eq!(settings.fft_size, defaults.fft_size);
        assert_eq!(settings.scale, defaults.scale);
        assert_eq!(settings.style, "wire-line");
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
