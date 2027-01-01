//! What a beatmap knows about its song: the beats, the notes and the parts that stand out.
//! Mappers place all of it by ear, so it arrives on time where listening alone comes late.
use crate::beatmap;
use std::{
    io,
    ops::{ControlFlow, Range},
    path::Path,
};

/// osu! plays audio this much later than a map says, and maps are timed to match.
const MAP_DELAY: f64 = 0.02;
/// Movement that starts just before a sound seems to land on it.
const RISE: f64 = 0.03;
/// How long a note takes to fade to a third. Fast runs fade sooner, so each of their notes
/// stands out.
const NOTE_DECAY: Range<f64> = 0.05..0.13;
/// Beats faster than this would flicker, so only every other one counts.
const SHORTEST_BEAT: f64 = 0.25;
const LONGEST_BEAT: f64 = 1.0;
/// How long a shockwave travels.
const WAVE_SECONDS: f64 = 0.8;
/// Notes this close together are meant to sound as one.
const CHORD: f64 = 0.002;
/// Seconds between the samples of the density curve, and how far around it each one looks.
const DENSITY_STEP: f64 = 0.25;
const DENSITY_REACH: f64 = 1.5;
/// Damaged or gimmick maps can claim any number of notes, repeats and seconds.
const MAX_NOTES: usize = 100_000;
const MAX_SLIDES: usize = 100;
const MAX_SECONDS: f64 = 24.0 * 3600.0;

pub(super) const MAX_TOUCHES: usize = 12;
pub(super) const MAX_WAVES: usize = 3;
/// Notes further back than this are never looked at, however long they are held.
const RECENT_NOTES: usize = 48;

/// Times are in seconds of the song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    /// The usual length of a beat, or zero without a known tempo.
    beat: f64,
    tempos: Vec<Tempo>,
    notes: Vec<Note>,
    kiai: Vec<Range<f64>>,
    /// When shockwaves start, and how strong they are.
    waves: Vec<(f64, f32)>,
    /// How busy the map is from its first note on, relative to its busiest parts.
    density: Vec<f32>,
    layout: Layout,
}

/// Where a map puts its notes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Layout {
    /// All over the playfield.
    #[default]
    Free,
    /// All in the same spot.
    Center,
    /// Side by side.
    Columns,
}

#[derive(Clone, Debug, PartialEq)]
struct Tempo {
    start: f64,
    /// The time between two pulses, which can be more or less than one beat of the map.
    pulse: f64,
    /// The number of pulses from one downbeat to the next.
    bar: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Note {
    start: f64,
    /// Later than the start while the note is held.
    end: f64,
    /// Horizontal and vertical playfield positions, from 0 to 1.
    from: [f32; 2],
    to: [f32; 2],
    /// How often a held note moves from one position to the other.
    slides: f64,
    spins: bool,
    accent: f32,
    decay: f64,
}

/// What the map says about one moment. Everything ranges from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Moment {
    /// Jumps up on every beat and falls until the next one. Downbeats reach higher.
    pub beat: f32,
    /// Jumps up with every note, by how much the note is accented.
    pub note: f32,
    /// Whether this is a highlight of the song.
    pub kiai: f32,
    /// Grows just before a highlight starts.
    pub tension: f32,
    /// Jumps up when it does.
    pub drop: f32,
    /// How intense this part is compared to the others.
    pub energy: f32,
    /// The notes themselves. Unused ones have no strength.
    pub touches: [Touch; MAX_TOUCHES],
    pub waves: [Wave; MAX_WAVES],
}

/// A note's place on the figure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Touch {
    /// Along a line, or clockwise around a circle from its right.
    pub at: f32,
    pub width: f32,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Wave {
    /// How far it has traveled.
    pub progress: f32,
    pub strength: f32,
}

impl Chart {
    /// All that is known about a song without a usable map.
    pub fn tempo(bpm: f64) -> Self {
        Self {
            beat: usual_beat(bpm).map_or(0.0, |beat| pulse(beat).0),
            ..Self::default()
        }
    }

    pub fn read(path: &Path, bpm: f64) -> io::Result<Self> {
        let mut source = Source::default();
        beatmap::sections(path, |section, line| {
            source.line(section, line.trim_start());
            ControlFlow::Continue(())
        })?;
        Ok(source.chart(bpm))
    }

    /// Without a map that times the song, the beats have to come from listening to it.
    pub(super) fn is_timed(&self) -> bool {
        !self.tempos.is_empty()
    }

    pub(super) fn beat_seconds(&self) -> Option<f32> {
        (self.beat > 0.0).then_some(self.beat as f32)
    }

    /// `round` places the notes around a circle instead of along a line.
    pub(super) fn at(&self, time: f64, round: bool) -> Moment {
        let kiai = self.kiai(time);
        Moment {
            beat: self.beat(time),
            note: self
                .recent(time)
                .map(|note| note.accent * envelope(time - note.start, note.decay))
                .fold(0.0, f32::max),
            kiai,
            tension: self.tension(time) * (1.0 - kiai),
            drop: self.drop(time),
            energy: self.energy(time).max(kiai),
            touches: self.touches(time, round),
            waves: self.waves(time),
        }
    }

    fn tempo_at(&self, time: f64) -> Option<&Tempo> {
        // The first one also covers what comes before it.
        let next = self.tempos.partition_point(|tempo| tempo.start <= time);
        self.tempos.get(next.saturating_sub(1))
    }

    fn beat(&self, time: f64) -> f32 {
        // The next beat starts to rise while this one still fades.
        let beats = [time, time + RISE].into_iter().filter_map(|until| {
            let tempo = self.tempo_at(until)?;
            let index = ((until - tempo.start) / tempo.pulse).floor();
            let age = time - tempo.start - index * tempo.pulse;
            let downbeat = index.rem_euclid(tempo.bar) < 0.5;
            Some(envelope(age, tempo.pulse * 0.3) * if downbeat { 1.0 } else { 0.8 })
        });
        beats.fold(0.0, f32::max)
    }

    fn next_downbeat(&self, time: f64) -> Option<f64> {
        let next = self.tempos.partition_point(|tempo| tempo.start <= time);
        let tempo = self.tempo_at(time)?;
        let bar = tempo.pulse * tempo.bar;
        let downbeat = tempo.start + ((time - tempo.start) / bar).ceil() * bar;
        let change = self.tempos.get(next).map_or(f64::INFINITY, |t| t.start);
        Some(downbeat.min(change))
    }

    fn kiai(&self, time: f64) -> f32 {
        let next = self.kiai.partition_point(|span| span.start <= time);
        let Some(span) = next.checked_sub(1).map(|last| &self.kiai[last]) else {
            return 0.0;
        };
        (1.0 - (time - span.end).max(0.0) / 1.0).max(0.0) as f32
    }

    fn drop(&self, time: f64) -> f32 {
        let next = self.kiai.partition_point(|span| span.start <= time);
        let last = next.checked_sub(1).map(|last| &self.kiai[last]);
        last.map_or(0.0, |span| envelope(time - span.start, 0.18))
    }

    fn tension(&self, time: f64) -> f32 {
        let next = self.kiai.partition_point(|span| span.start <= time);
        let Some((span, tempo)) = self.kiai.get(next).zip(self.tempo_at(time)) else {
            return 0.0;
        };
        let lead = (tempo.pulse * tempo.bar).clamp(0.8, 2.0);
        (1.0 - (span.start - time) / lead).max(0.0).powi(2) as f32
    }

    fn energy(&self, time: f64) -> f32 {
        const UNMAPPED: f32 = 0.4;
        let Some(first) = self.notes.first() else {
            return UNMAPPED;
        };
        let at = (time - first.start) / DENSITY_STEP;
        let sample = |index: f64| {
            let inside = index >= 0.0 && index < self.density.len() as f64;
            let density = inside.then(|| self.density[index as usize]);
            density.map_or(UNMAPPED, |density| 0.15 + 0.5 * density)
        };
        let (low, high) = (sample(at.floor()), sample(at.floor() + 1.0));
        low + (high - low) * (at - at.floor()) as f32
    }

    /// The notes that may still show, latest first.
    fn recent(&self, time: f64) -> impl Iterator<Item = &Note> {
        let next = self.notes.partition_point(|note| note.start < time + RISE);
        self.notes[..next].iter().rev().take(RECENT_NOTES)
    }

    fn touches(&self, time: f64, round: bool) -> [Touch; MAX_TOUCHES] {
        let mut touches = [Touch::default(); MAX_TOUCHES];
        let mut shown = touches.iter_mut();
        for note in self.recent(time) {
            let struck = note.accent * envelope(time - note.start, note.decay);
            // Silent notes stay silent while they are held.
            let held = if note.end > note.start && time >= note.start && note.accent > 0.1 {
                0.5 * envelope((time - note.end).max(0.0), note.decay)
            } else {
                0.0
            };
            let strength = struck.max(held);
            if strength < 0.02 {
                continue;
            }
            let Some(touch) = shown.next() else { break };
            *touch = Touch {
                strength,
                ..self.place(note, time, round)
            };
        }
        touches
    }

    fn place(&self, note: &Note, time: f64, round: bool) -> Touch {
        const NARROW: f32 = 0.05;
        const WIDE: f32 = 0.3;
        let touch = |at, width| Touch {
            at,
            width,
            strength: 0.0,
        };
        let held = time.clamp(note.start, note.end) - note.start;
        if note.spins {
            return touch((held * 1.5).fract() as f32, 1.5 * NARROW);
        }
        let length = note.end - note.start;
        let along = if length > 0.0 {
            // Every other slide runs backwards.
            let slides = held / length * note.slides;
            let turned = slides.rem_euclid(2.0);
            turned.min(2.0 - turned) as f32
        } else {
            0.0
        };
        let [x, y] = [0, 1].map(|i| note.from[i] + (note.to[i] - note.from[i]) * along);
        match self.layout {
            Layout::Center => touch(0.5, WIDE),
            Layout::Columns => touch(x, NARROW),
            Layout::Free if !round => touch(x, NARROW),
            Layout::Free => {
                // The nearer to the middle, the more of the circle feels it.
                let (x, y) = ((x - 0.5) * 4.0, (y - 0.5) * 3.0);
                let edge = (x.hypot(y) / 0.9).min(1.0);
                touch(
                    (y.atan2(x) / std::f32::consts::TAU).rem_euclid(1.0),
                    WIDE + (NARROW - WIDE) * edge,
                )
            }
        }
    }

    fn waves(&self, time: f64) -> [Wave; MAX_WAVES] {
        let next = self.waves.partition_point(|&(start, _)| start <= time);
        let mut waves = [Wave::default(); MAX_WAVES];
        for (wave, &(start, strength)) in waves.iter_mut().zip(self.waves[..next].iter().rev()) {
            let progress = (time - start) / WAVE_SECONDS;
            if progress < 1.0 {
                *wave = Wave {
                    progress: progress as f32,
                    strength,
                };
            }
        }
        waves
    }
}

/// Rises to 1 just before the age of zero and falls off after it.
fn envelope(age: f64, decay: f64) -> f32 {
    (if age < 0.0 {
        ((age + RISE) / RISE).max(0.0).powi(2)
    } else {
        (-age / decay).exp()
    }) as f32
}

fn usual_beat(bpm: f64) -> Option<f64> {
    Some(60.0 / bpm).filter(|beat| *beat > 0.0 && beat.is_finite())
}

/// Brings a beat into the range that feels like one. Also returns how many beats that makes.
fn pulse(beat: f64) -> (f64, f64) {
    let mut beats = 1.0;
    while beat * beats < SHORTEST_BEAT {
        beats *= 2.0;
    }
    while beat * beats > LONGEST_BEAT {
        beats *= 0.5;
    }
    (beat * beats, beats)
}

/// A map as its file has it, in milliseconds and pixels.
#[derive(Default)]
struct Source {
    delay: f64,
    mode: u8,
    slider_speed: Option<f64>,
    points: Vec<Point>,
    objects: Vec<Object>,
}

struct Point {
    time: f64,
    /// Red lines have a beat in milliseconds. Green ones change the speed of sliders.
    beat: Option<f64>,
    speed: f64,
    meter: f64,
    volume: f32,
    kiai: bool,
}

struct Object {
    time: f64,
    from: [f64; 2],
    to: [f64; 2],
    kind: Kind,
    sounds: Vec<u32>,
}

enum Kind {
    Circle,
    Slider { length: f64, slides: usize },
    Spinner { end: f64 },
    Hold { end: f64 },
}

const WHISTLE: u32 = 2;
const FINISH: u32 = 4;
const CLAP: u32 = 8;

impl Source {
    /// Lines that make no sense are skipped, as osu! does.
    fn line(&mut self, section: &str, line: &str) {
        if line.starts_with("//") {
            return;
        }
        match section {
            "" => {
                if let Some(version) = line.strip_prefix("osu file format v") {
                    // osu! moved everything by this much when it introduced version 5.
                    let early = version.trim().parse::<u32>().is_ok_and(|v| v < 5);
                    self.delay = if early { 24.0 } else { 0.0 };
                }
            }
            "General" | "Difficulty" => {
                let Some((key, value)) = line.split_once(':') else {
                    return;
                };
                match key.trim() {
                    "Mode" => self.mode = value.trim().parse().unwrap_or(0),
                    "SliderMultiplier" => self.slider_speed = finite(value),
                    _ => {}
                }
            }
            "TimingPoints" => self.points.extend(point(line)),
            "HitObjects" if self.objects.len() < MAX_NOTES => self.objects.extend(object(line)),
            _ => {}
        }
    }

    fn chart(mut self, bpm: f64) -> Chart {
        let seconds = |time: f64| (time + self.delay) / 1000.0 + MAP_DELAY;
        self.points.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut chart = Chart {
            layout: match self.mode {
                1 => Layout::Center,
                2 | 3 => Layout::Columns,
                _ => Layout::Free,
            },
            ..Chart::tempo(bpm)
        };

        let usual = usual_beat(bpm);
        for point in &self.points {
            let Some(beat) = point.beat.map(|beat| beat / 1000.0) else {
                continue;
            };
            // Maps abuse extreme tempos for visual effects, which the song's own tempo reveals.
            let odd = usual.filter(|usual| !(0.24..=4.1).contains(&(beat / usual)));
            let (pulse, beats) = pulse(odd.unwrap_or(beat));
            chart.tempos.push(Tempo {
                start: seconds(point.time),
                pulse,
                bar: (point.meter / beats).max(1.0),
            });
        }
        let end = self.objects.iter().map(|object| object.time);
        let end = seconds(end.fold(0.0, f64::max));
        let mut start = None;
        for point in &self.points {
            match (point.kiai, start) {
                (true, None) => start = Some(seconds(point.time)),
                (false, Some(from)) => {
                    chart.kiai.push(from..seconds(point.time));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = start {
            chart.kiai.push(from..end.max(from));
        }

        let loud = self.loud_volume();
        for object in &self.objects {
            if chart.notes.len() < MAX_NOTES {
                self.add_notes(object, &mut chart, loud, seconds);
            }
        }
        chart.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        merge_chords(&mut chart.notes);
        let mut next = f64::INFINITY;
        for index in (0..chart.notes.len()).rev() {
            let note = &mut chart.notes[index];
            note.decay = (0.6 * (next - note.start)).clamp(NOTE_DECAY.start, NOTE_DECAY.end);
            if index > 0 && chart.notes[index - 1].start < chart.notes[index].start - CHORD {
                next = chart.notes[index].start;
            }
        }
        add_kiai_waves(&mut chart);
        chart.density = density(&chart.notes);
        chart
    }

    fn point_at(&self, time: f64) -> Option<&Point> {
        let next = self.points.partition_point(|point| point.time <= time);
        self.points.get(next.saturating_sub(1))
    }

    /// The volume of the louder parts, which the accents of all notes are measured against.
    fn loud_volume(&self) -> f32 {
        let volumes = self.objects.iter().map(|object| self.volume(object.time));
        let mut volumes: Vec<_> = volumes.collect();
        volumes.sort_by(f32::total_cmp);
        let loud = volumes.get(volumes.len() * 9 / 10);
        loud.copied().unwrap_or(100.0).max(1.0)
    }

    fn volume(&self, time: f64) -> f32 {
        // osu! allows for lines that are a few milliseconds late.
        self.point_at(time + 5.0)
            .map_or(100.0, |point| point.volume)
    }

    fn add_notes(
        &self,
        object: &Object,
        chart: &mut Chart,
        loud: f32,
        seconds: impl Fn(f64) -> f64,
    ) {
        let place =
            |[x, y]: [f64; 2]| [x / 512.0, y / 384.0].map(|value| value.clamp(0.0, 1.0) as f32);
        let (from, to) = (place(object.from), place(object.to));
        // Also sends out the shockwave of a cymbal.
        let accent = |chart: &mut Chart, time: f64, edge: usize, base: f32| {
            let sound = object.sounds.get(edge).copied().unwrap_or(0);
            let mut accent = base;
            for (bit, extra) in [(WHISTLE, 0.08), (CLAP, 0.2), (FINISH, 0.4)] {
                if sound & bit != 0 {
                    accent += extra;
                }
            }
            if let Some(tempo) = chart.tempo_at(seconds(time)) {
                let pulses = (seconds(time) - tempo.start) / tempo.pulse;
                if (pulses - pulses.round()).abs() * tempo.pulse < 0.01 {
                    accent += 0.15;
                }
            }
            // Mappers turn the volume down for quiet parts, and to nothing for silent ends.
            let volume = (self.volume(time) / loud).min(1.0);
            if volume < 0.12 {
                return 0.0;
            }
            if sound & FINISH != 0 {
                chart.waves.push((seconds(time), 0.6));
            }
            (accent * (0.2 + 0.8 * volume)).min(1.0)
        };
        let note = |start: f64, end: f64, accent: f32| Note {
            start: seconds(start),
            end: seconds(end),
            from,
            to,
            slides: 1.0,
            spins: false,
            accent,
            decay: NOTE_DECAY.end,
        };
        let time = object.time;
        let main = accent(chart, time, 0, 0.4);
        match object.kind {
            Kind::Circle => chart.notes.push(note(time, time, main)),
            Kind::Hold { end } => chart.notes.push(note(time, end.max(time), main)),
            Kind::Spinner { end } => {
                chart.notes.push(Note {
                    spins: true,
                    ..note(time, end.max(time), 0.4)
                });
                chart.notes.push(note(end, end, main));
            }
            Kind::Slider { length, slides } => {
                let speed = self.slider_speed.unwrap_or(1.4);
                let slide = self.slide(time, length, speed);
                // Several of the extreme sliders in gimmick maps would never end.
                let slide = if (slide * slides as f64) < MAX_SECONDS * 1000.0 {
                    slide
                } else {
                    0.0
                };
                chart.notes.push(Note {
                    slides: slides as f64,
                    ..note(time, time + slide * slides as f64, main)
                });
                if slide <= 0.0 {
                    return;
                }
                for edge in 1..=slides {
                    let at = time + slide * edge as f64;
                    let base = if edge == slides { 0.2 } else { 0.3 };
                    let spot = if edge % 2 == 1 { to } else { from };
                    let struck = Note {
                        from: spot,
                        to: spot,
                        ..note(at, at, accent(chart, at, edge, base))
                    };
                    chart.notes.push(struck);
                }
            }
        }
    }

    /// How long a slider of this length takes from one end to the other.
    fn slide(&self, time: f64, length: f64, speed: f64) -> f64 {
        let next = self.points.partition_point(|point| point.time <= time);
        let before = &self.points[..next];
        let beat = before.iter().rev().find_map(|point| point.beat);
        let beat = beat.or_else(|| self.points.iter().find_map(|point| point.beat));
        let velocity = before.last().map_or(1.0, |point| point.speed);
        let duration = length / (100.0 * speed * velocity) * beat.unwrap_or(0.0);
        if duration.is_finite() {
            duration.max(0.0)
        } else {
            0.0
        }
    }
}

/// Highlights send out a shockwave when they start and with each of their downbeats, in
/// addition to those of the cymbals.
fn add_kiai_waves(chart: &mut Chart) {
    const APART: f64 = 0.24;
    let mut waves = std::mem::take(&mut chart.waves);
    for span in &chart.kiai {
        waves.push((span.start, 1.0));
        let mut time = span.start + APART;
        while let Some(downbeat) = chart.next_downbeat(time)
            && downbeat < span.end - APART
            && waves.len() < MAX_NOTES
        {
            waves.push((downbeat, 0.45));
            time = downbeat + APART;
        }
    }
    waves.sort_by(|a, b| a.0.total_cmp(&b.0));
    waves.dedup_by(|next, kept| {
        let close = next.0 - kept.0 < APART;
        if close {
            kept.1 = kept.1.max(next.1);
        }
        close
    });
    chart.waves = waves;
}

/// Notes at the same time make a chord, which counts for more than each of them.
fn merge_chords(notes: &mut [Note]) {
    for chord in notes.chunk_by_mut(|a, b| b.start - a.start < CHORD) {
        let extra = 0.07 * (chord.len() - 1) as f32;
        for note in chord.iter_mut().filter(|note| note.accent > 0.1) {
            note.accent = (note.accent + extra).min(1.0);
        }
    }
}

fn density(notes: &[Note]) -> Vec<f32> {
    let (Some(first), Some(last)) = (notes.first(), notes.last()) else {
        return Vec::new();
    };
    let count = ((last.start - first.start).min(MAX_SECONDS) / DENSITY_STEP) as usize + 1;
    let (mut from, mut to, mut sum) = (0, 0, 0.0);
    let mut density: Vec<f32> = (0..count)
        .map(|index| {
            let time = first.start + index as f64 * DENSITY_STEP;
            while to < notes.len() && notes[to].start < time + DENSITY_REACH {
                sum += f64::from(notes[to].accent);
                to += 1;
            }
            while notes[from].start < time - DENSITY_REACH {
                sum -= f64::from(notes[from].accent);
                from += 1;
            }
            sum.max(0.0) as f32
        })
        .collect();
    let mut sorted = density.clone();
    sorted.sort_by(f32::total_cmp);
    let busy = sorted[sorted.len() * 9 / 10].max(f32::EPSILON);
    for value in &mut density {
        *value = (*value / busy).min(1.0);
    }
    density
}

/// Times further out than any song leave no room for calculating with them.
fn finite(value: &str) -> Option<f64> {
    let value = value.trim().parse::<f64>().ok()?;
    (value.abs() < MAX_SECONDS * 1000.0).then_some(value)
}

fn point(line: &str) -> Option<Point> {
    let mut fields = line.split(',');
    let time = finite(fields.next()?)?;
    let beat = fields.next()?.trim().parse::<f64>().ok()?;
    let mut number = |default: f64| fields.next().and_then(finite).unwrap_or(default);
    let meter = number(4.0);
    let (_, _, volume) = (number(0.0), number(0.0), number(100.0));
    let red = number(1.0) != 0.0;
    let effects = number(0.0) as i64;
    if red && !(beat > 0.0 && beat.is_finite()) {
        return None;
    }
    Some(Point {
        time,
        beat: red.then_some(beat),
        speed: if beat < 0.0 {
            (-100.0 / beat).clamp(0.1, 10.0)
        } else {
            1.0
        },
        meter: meter.clamp(1.0, 32.0).floor(),
        volume: volume.clamp(0.0, 100.0) as f32,
        kiai: effects & 1 != 0,
    })
}

fn object(line: &str) -> Option<Object> {
    let fields: Vec<&str> = line.split(',').collect();
    let number = |index: usize| fields.get(index).copied().and_then(finite);
    let from = [number(0)?, number(1)?];
    let time = number(2)?;
    let kind = number(3)? as u32;
    let sound = number(4).unwrap_or(0.0) as u32;
    let mut to = from;
    let mut sounds = vec![sound];
    let kind = if kind & 1 != 0 {
        Kind::Circle
    } else if kind & 2 != 0 {
        let slides = number(6).unwrap_or(1.0).clamp(1.0, MAX_SLIDES as f64) as usize;
        // The last point of the curve is close enough to where the slider ends.
        let end = fields.get(5).and_then(|curve| curve.rsplit('|').next());
        if let Some((x, y)) = end.and_then(|end| end.split_once(':'))
            && let Some(end) = finite(x).zip(finite(y))
        {
            to = end.into();
        }
        if let Some(edges) = fields.get(8).filter(|edges| !edges.is_empty()) {
            let edges = edges.split('|').take(slides + 1);
            sounds = edges.map(|edge| edge.parse().unwrap_or(0)).collect();
        }
        Kind::Slider {
            length: number(7).unwrap_or(0.0),
            slides,
        }
    } else if kind & 8 != 0 {
        Kind::Spinner {
            end: number(5).unwrap_or(time).max(time),
        }
    } else if kind & 128 != 0 {
        let end = fields.get(5).and_then(|field| field.split(':').next());
        Kind::Hold {
            end: end.and_then(finite).unwrap_or(time),
        }
    } else {
        return None;
    };
    Some(Object {
        time,
        from,
        to,
        kind,
        sounds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(text: &str, bpm: f64) -> Chart {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, text).unwrap();
        Chart::read(file.path(), bpm).unwrap()
    }

    /// Two beats a second in bars of four, and a highlight from 8 to 12 seconds.
    const TIMING: &str = "osu file format v14\r\n[TimingPoints]\r\n\
        0,500,4,2,0,100,1,0\r\n8000,-50,4,2,0,100,0,1\r\n12000,-100,4,2,0,10,0,0\r\n";

    fn with_notes(notes: &str) -> Chart {
        chart(&format!("{TIMING}[HitObjects]\n{notes}"), 120.0)
    }

    /// What the chart says when something at this time of the map is heard.
    fn at(chart: &Chart, map_time: f64) -> Moment {
        chart.at(map_time + MAP_DELAY, true)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn beats_strike_on_time_and_downbeats_strike_harder() {
        let chart = with_notes("");
        for (time, strength) in [(0.0, 1.0), (0.5, 0.8), (1.5, 0.8), (2.0, 1.0), (4.0, 1.0)] {
            assert!(close(at(&chart, time).beat, strength), "{time}");
            // It starts to rise a moment earlier and has faded before the next one does.
            let rising = at(&chart, time - 0.01).beat;
            assert!(rising > 0.2 && rising < strength, "{time} {rising}");
            assert!(at(&chart, time - 0.05).beat < 0.1);
        }
        // The first line also covers what comes before it.
        assert!(close(at(&chart, -2.0).beat, 1.0));
    }

    #[test]
    fn fast_and_gimmick_tempos_turn_into_beats_one_can_feel() {
        let line = |beat: f64| format!("[TimingPoints]\n0,{beat},4,2,0,100,1,0\n");
        // 300 BPM pulses with every other beat, so a bar has two of them.
        let fast = chart(&line(200.0), 300.0);
        assert!(close(at(&fast, 0.4).beat, 0.8) && at(&fast, 0.2).beat < 0.3);
        assert!(close(at(&fast, 0.8).beat, 1.0));
        // Only the song's own tempo tells that nobody hears 60000 BPM.
        let gimmick = chart(&line(1.0), 120.0);
        assert!(close(at(&gimmick, 0.5).beat, 0.8) && at(&gimmick, 0.25).beat < 0.3);
        for bpm in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MIN_POSITIVE / 4.0] {
            assert_eq!(Chart::tempo(bpm).beat_seconds(), None, "{bpm}");
        }
        assert_eq!(Chart::tempo(120.0).beat_seconds(), Some(0.5));
        assert!(!Chart::tempo(120.0).is_timed() && gimmick.is_timed());
    }

    #[test]
    fn highlights_build_up_drop_and_fade() {
        let chart = with_notes("256,192,1000,1,0\n256,192,20000,1,0\n");
        let before = at(&chart, 5.0);
        assert_eq!((before.kiai, before.tension, before.drop), (0.0, 0.0, 0.0));
        let building = [6.5, 7.0, 7.5, 7.9].map(|time| at(&chart, time).tension);
        assert!(building.is_sorted() && building[0] > 0.0 && building[3] > 0.8);
        let drop = at(&chart, 8.0);
        assert!(close(drop.drop, 1.0) && close(drop.kiai, 1.0) && close(drop.energy, 1.0));
        assert_eq!(drop.tension, 0.0);
        let strongest = |time| at(&chart, time).waves.map(|wave| wave.strength)[0];
        assert_eq!((strongest(8.01), strongest(10.01)), (1.0, 0.45));
        assert_eq!(strongest(12.5), 0.0);
        let after = [12.0, 12.5, 13.1].map(|time| at(&chart, time).kiai);
        assert!(close(after[0], 1.0) && close(after[1], 0.5) && after[2] == 0.0);
    }

    #[test]
    fn notes_follow_sliders_from_edge_to_edge() {
        // Half a second per slide at first, then a quarter once the green line doubles it.
        let slider = |time| format!("0,192,{time},2,0,L|512:192,2,140,0|8|4\n");
        let chart = with_notes(&(slider(1000) + &slider(8000)));
        let starts: Vec<_> = chart
            .notes
            .iter()
            .map(|note| note.start - MAP_DELAY)
            .collect();
        let expected = [1.0, 1.5, 2.0, 8.0, 8.25, 8.5];
        assert!(
            starts
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-9)
        );
        let place = |time: f64| {
            let touch = chart.at(time + MAP_DELAY, false).touches;
            let held = touch.iter().rfind(|touch| touch.strength > 0.0);
            held.unwrap().at
        };
        assert!(close(place(1.25), 0.5) && close(place(1.4), 0.8));
        assert!(close(place(1.75), 0.5) && close(place(1.9), 0.2));
        // The cymbal at the end sends out a wave, which the clap before it does not.
        assert_eq!(at(&chart, 1.51).waves[0].strength, 0.0);
        assert_eq!(at(&chart, 2.01).waves[0].strength, 0.6);
    }

    #[test]
    fn accents_come_from_sounds_volume_beats_and_chords() {
        let chart = with_notes(
            "0,0,1100,1,0\n0,0,2000,1,0\n0,0,3000,1,8\n0,0,4000,1,4\n\
             0,0,5000,1,0\n99,0,5000,1,0\n0,0,14000,1,4\n",
        );
        let accent = |time| at(&chart, time).note;
        let order = [1.1, 2.0, 5.0, 3.0, 4.0].map(accent);
        assert!(order.is_sorted_by(|a, b| a < b), "{order:?}");
        // The last line all but mutes what comes after it.
        let muted = at(&chart, 14.0);
        assert!(muted.note < 0.001 && muted.waves[0].strength == 0.0);
    }

    #[test]
    fn notes_sit_where_the_mode_puts_them() {
        let place = |mode: u8, x: u32, y: u32, round: bool| {
            let general = format!("[General]\nMode: {mode}\n");
            let chart = chart(
                &format!("{general}{TIMING}[HitObjects]\n{x},{y},1000,1,0\n"),
                120.0,
            );
            let touch = chart.at(1.0 + MAP_DELAY, round).touches[0];
            assert!(touch.strength > 0.0);
            touch
        };
        // Right, below, left and above the middle, clockwise as the visualizer draws.
        for (x, y, turn) in [
            (512, 192, 0.0),
            (256, 384, 0.25),
            (0, 192, 0.5),
            (256, 0, 0.75),
        ] {
            assert!(close(place(0, x, y, true).at, turn));
            assert!(close(place(0, x, y, false).at, x as f32 / 512.0));
        }
        assert!(place(0, 256, 192, true).width > 4.0 * place(0, 512, 192, true).width);
        assert!(place(1, 256, 192, false).width > 4.0 * place(3, 64, 192, false).width);
        assert!(close(place(3, 64, 192, true).at, 0.125));
    }

    #[test]
    fn early_versions_were_shifted() {
        let old = chart(&TIMING.replace("v14", "v3"), 120.0);
        assert!(close(at(&old, 0.524).beat, 0.8));
    }

    #[test]
    fn damaged_maps_stay_within_bounds() {
        let nothing = chart("", 0.0);
        assert!(!nothing.is_timed());
        let junk = "[TimingPoints]\n,,\nNaN,NaN\n0,NaN,4,2,0,100,1,1\n0,-0,4,2,0,1,0,1\n\
            1e300,1,1\n5,1e-300,0,0,0,NaN,1,1\n9,1e300,1e9,0,0,-5,1,0\n12,-1e-9\n12,-inf\n\
            [Difficulty]\nSliderMultiplier:0\n[HitObjects]\n1,2,3\n1,2,3,64,0\n-9e9,NaN,1,1,0\n\
            -9e9,9e9,1,1,99999\n5,5,20,2,0,,1e9,1e9\n5,5,20,2,0,B|:|,-1,-5,|||\n\
            5,5,20,2,0,B|1:2,1000000,1e-9,1|2\n5,5,-50,8,0,-90\n5,5,30,128,4,9e8:0\n[]\n";
        for bpm in [0.0, 1e-3, 174.0, 1e9] {
            let chart = chart(junk, bpm);
            assert!(chart.notes.len() < 500);
            for time in [-1e9, -1.0, 0.0, 0.02, 0.05, 1.0, 1e9] {
                for round in [false, true] {
                    let moment = chart.at(time, round);
                    let touches = moment.touches.map(|touch| touch.strength);
                    let waves = moment.waves.map(|wave| wave.progress * wave.strength);
                    let values = [
                        moment.beat,
                        moment.note,
                        moment.kiai,
                        moment.tension,
                        moment.drop,
                        moment.energy,
                    ];
                    for value in values.iter().chain(&touches).chain(&waves) {
                        assert!((0.0..=1.0).contains(value), "{bpm} {time} {moment:?}");
                    }
                    assert!(moment.touches.iter().all(|touch| touch.at.is_finite()));
                }
            }
        }
    }

    #[test]
    fn busy_parts_have_more_energy_than_calm_ones() {
        let notes: String = (0..20)
            .map(|i| 1000 + i * 1000)
            .chain((0..80).map(|i| 21_000 + i * 125))
            .map(|time| format!("9,9,{time},1,0\n"))
            .collect();
        let chart = chart(
            &format!("[TimingPoints]\n0,500\n[HitObjects]\n{notes}"),
            0.0,
        );
        let [outside, calm, busy] = [-9.0, 10.0, 25.0].map(|time| at(&chart, time).energy);
        assert!(calm < outside && outside < busy, "{calm} {outside} {busy}");
    }
}
