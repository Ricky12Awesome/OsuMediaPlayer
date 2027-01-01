//! Reads storyboards and tells what they show at any moment.
use super::{
    Source,
    timeline::{Command, Timeline},
};
use crate::{
    beatmap,
    model::{Asset, filename_key},
};
use std::{
    collections::HashMap,
    io,
    ops::{ControlFlow, Range},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Storyboards are laid out for a screen of this size. Widescreen ones extend past its sides.
pub(super) const SCREEN: [f32; 2] = [640.0, 480.0];
/// Damaged files can claim any number of sprites and frames, or grow without end as their
/// variables are filled in. Real ones stay far below.
const MAX_SPRITES: usize = 250_000;
const MAX_FRAMES: u32 = 10_000;
const MAX_LINE: usize = 64 << 10;
const MAX_VARIABLE: usize = 1 << 10;
const MAX_NUMBER: f64 = i32::MAX as f64;
/// The plain background comes back when a storyboard that draws its own shows nothing for this
/// many milliseconds, and how long it fades. osu! keeps the screen black, which makes sense
/// behind a playfield. Shorter pauses are cuts that belong to the show.
const MIN_PAUSE: f32 = 5000.0;
const FADE: f32 = 1000.0;

#[derive(Default)]
pub(super) struct Scene {
    /// In the order they are drawn.
    pub sprites: Vec<Sprite>,
    pub widescreen: bool,
    /// When to show the map's background behind it, in order.
    background: Vec<Range<f32>>,
}

/// A picture that its commands move around. Times are in milliseconds.
#[derive(Clone, Debug, Default)]
pub(super) struct Sprite {
    /// From its first visible command until its last one ends.
    pub life: Range<f32>,
    /// When its first command starts, which also starts its animation.
    born: f32,
    frames: Frames,
    /// The part of the picture that sits at its position, from 0 to 1.
    origin: [f32; 2],
    position: [f32; 2],
    x: Timeline<f32>,
    y: Timeline<f32>,
    scale: Timeline<f32>,
    stretch: Timeline<[f32; 2]>,
    rotation: Timeline<f32>,
    alpha: Timeline<f32>,
    color: Timeline<[f32; 3]>,
    flip_x: Timeline<()>,
    flip_y: Timeline<()>,
    additive: Timeline<()>,
}

/// The images that a sprite shows one after another.
#[derive(Clone, Debug, Default)]
struct Frames {
    /// Their places in the source's images. Missing files leave gaps.
    images: Arc<[Option<u32>]>,
    /// How many there should be. Those without an image at the end are left out.
    count: u32,
    delay: f32,
    once: bool,
}

/// Where a sprite's picture goes: a corner and the edges that start there. Colors are
/// premultiplied, and additive sprites have no alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Quad {
    pub corner: [f32; 2],
    pub across: [f32; 2],
    pub down: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Property {
    Move,
    X,
    Y,
    Scale,
    Stretch,
    Rotation,
    Alpha,
    Color,
    FlipX,
    FlipY,
    Additive,
}

impl Sprite {
    fn push(&mut self, property: Property, command: Command<[f32; 3]>) {
        let first = command.map(|[value, ..]| value);
        match property {
            Property::Move => {
                self.x.push(first);
                self.y.push(command.map(|[_, y, _]| y));
            }
            Property::X => self.x.push(first),
            Property::Y => self.y.push(first),
            Property::Scale => self.scale.push(first),
            Property::Stretch => self.stretch.push(command.map(|[x, y, _]| [x, y])),
            Property::Rotation => self.rotation.push(first),
            Property::Alpha => self.alpha.push(first),
            Property::Color => self.color.push(command.map(|rgb| rgb.map(|c| c / 255.0))),
            Property::FlipX => self.flip_x.push(command.map(|_| ())),
            Property::FlipY => self.flip_y.push(command.map(|_| ())),
            Property::Additive => self.additive.push(command.map(|_| ())),
        }
        // Everything else waits for the last command.
        self.life.start = self.life.start.min(command.start);
        self.life.end = self.life.end.max(command.last_end());
    }

    /// Returns None for sprites that never show anything.
    fn finish(mut self) -> Option<Self> {
        self.x.sort();
        self.y.sort();
        self.scale.sort();
        self.stretch.sort();
        self.rotation.sort();
        self.alpha.sort();
        self.color.sort();
        self.flip_x.sort();
        self.flip_y.sort();
        self.additive.sort();
        self.born = self.life.start;
        // Many sprites are hidden long before they appear.
        if self.alpha.first().is_some_and(|first| first.from == 0.0) {
            let visible = self.alpha.commands().iter();
            let visible = visible.filter(|command| command.from > 0.0 || command.to > 0.0);
            let start = visible.map(|command| command.start).reduce(f32::min);
            self.life.start = start.unwrap_or(f32::INFINITY);
        }
        let shown =
            self.life.start < self.life.end && self.frames.images.iter().any(Option::is_some);
        shown.then_some(self)
    }

    /// Passes the times in which it can be seen to `visit`.
    fn shown(&self, mut visit: impl FnMut(Range<f32>)) {
        let commands = self.alpha.commands();
        if commands.is_empty() || commands.iter().any(|command| command.count > 1) {
            return visit(self.life.clone());
        }
        let mut start = self.life.start;
        for (index, command) in commands.iter().enumerate() {
            let next = commands.get(index + 1).map(|next| next.start);
            let end = next.unwrap_or(self.life.end).min(self.life.end);
            if command.to > 0.0 {
                visit(start..end);
            } else if command.from > 0.0 {
                visit(start..command.end.min(end));
            }
            start = end.max(start);
        }
    }

    /// Where the image that it shows is among the source's images.
    fn image(&self, time: f32) -> Option<u32> {
        let frames = &self.frames;
        let frame = ((time - self.born) / frames.delay).max(0.0) as u32;
        let frame = if frames.once {
            frame.min(frames.count - 1)
        } else {
            frame % frames.count
        };
        *frames.images.get(frame as usize)?
    }

    /// Passes every image that it shows within `span`, and when it first does, to `visit`.
    pub fn images(&self, span: &Range<f32>, mut visit: impl FnMut(u32, f32)) {
        let start = span.start.max(self.life.start);
        let end = span.end.min(self.life.end);
        if start >= end {
            return;
        }
        let delay = self.frames.delay;
        let first = ((start - self.born) / delay).floor();
        let steps = ((end - self.born) / delay).ceil() - first;
        for step in 0..(steps as u32).clamp(1, self.frames.count) {
            let time = (self.born + (first + step as f32) * delay).max(start);
            // The middle of a frame cannot round into another one.
            if let Some(image) = self.image(self.born + (first + step as f32 + 0.5) * delay) {
                visit(image, time);
            }
        }
    }

    /// Its image and where to draw it. `size` knows the size of the images that can be drawn.
    pub fn quad(
        &self,
        time: f32,
        mut size: impl FnMut(u32) -> Option<[f32; 2]>,
    ) -> Option<(u32, Quad)> {
        if !self.life.contains(&time) {
            return None;
        }
        // osu! wraps higher values around, and storyboards flicker with that on purpose.
        let alpha = self.alpha.at(time).unwrap_or(1.0);
        let alpha = if alpha > 1.0 { alpha % 1.0 } else { alpha };
        if alpha <= 0.0 {
            return None;
        }
        let image = self.image(time)?;
        let size = size(image)?;
        let scale = self.scale.at(time).unwrap_or(1.0);
        let stretch = self.stretch.at(time).unwrap_or([1.0; 2]);
        let (sin, cos) = self.rotation.at(time).unwrap_or(0.0).sin_cos();
        let turn = |[x, y]: [f32; 2]| [x * cos - y * sin, x * sin + y * cos];
        let edge: [f32; 2] = std::array::from_fn(|i| size[i] * scale * stretch[i].abs());
        let [mut across, mut down] = [turn([edge[0], 0.0]), turn([0.0, edge[1]])];
        let offset = turn([-edge[0] * self.origin[0], -edge[1] * self.origin[1]]);
        let mut corner = [
            self.x.at(time).unwrap_or(self.position[0]) + offset[0],
            self.y.at(time).unwrap_or(self.position[1]) + offset[1],
        ];
        // Flipped pictures keep their place, wherever their origin is.
        for (edge, flipped) in [
            (&mut across, self.flip_x.active(time) != (stretch[0] < 0.0)),
            (&mut down, self.flip_y.active(time) != (stretch[1] < 0.0)),
        ] {
            if flipped {
                corner = [corner[0] + edge[0], corner[1] + edge[1]];
                *edge = edge.map(|length| -length);
            }
        }
        let [r, g, b] = self.color.at(time).unwrap_or([1.0; 3]);
        let opacity = if self.additive.active(time) {
            0.0
        } else {
            alpha
        };
        let quad = Quad {
            corner,
            across,
            down,
            color: [r * alpha, g * alpha, b * alpha, opacity],
        };
        Some((image, quad))
    }
}

impl Scene {
    /// Returns None once `cancelled` is set.
    pub fn read(source: &Source, cancelled: &AtomicBool) -> io::Result<Option<Self>> {
        let mut reader = Reader::new(&source.images, source.background.as_ref());
        for path in &source.files {
            reader.version = None;
            beatmap::sections(path, |section, line| {
                reader.line(section, line);
                if cancelled.load(Ordering::Relaxed) {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })?;
            reader.finish_sprite();
        }
        Ok((!cancelled.load(Ordering::Relaxed)).then(|| reader.scene()))
    }

    /// How opaque the map's background is.
    pub fn background(&self, time: f32) -> f32 {
        let next = self.background.partition_point(|span| span.end <= time);
        self.background.get(next).map_or(0.0, |span| {
            ((time - span.start).min(span.end - time) / FADE).clamp(0.0, 1.0)
        })
    }
}

struct Reader<'a> {
    images: &'a [Asset],
    background: Option<String>,
    version: Option<u32>,
    variables: Vec<(String, String)>,
    /// Background, pass, foreground and overlay, from back to front.
    layers: [Vec<Sprite>; 4],
    count: usize,
    frames: HashMap<(String, u32), Arc<[Option<u32>]>>,
    sprite: Option<(usize, Sprite)>,
    group: Group,
    widescreen: bool,
    replaces_background: bool,
}

/// What commands at the current depth belong to.
#[derive(Default)]
enum Group {
    #[default]
    Sprite,
    /// Their length is only known after the last one.
    Loop {
        start: f32,
        count: u32,
        commands: Vec<(Property, Command<[f32; 3]>)>,
    },
    /// These wait for hit sounds, or for the player to pass or fail.
    Trigger,
}

impl<'a> Reader<'a> {
    fn new(images: &'a [Asset], background: Option<&Asset>) -> Self {
        Self {
            images,
            background: background.map(|asset| filename_key(&asset.name).into_owned()),
            version: None,
            variables: Vec::new(),
            layers: Default::default(),
            count: 0,
            frames: HashMap::new(),
            sprite: None,
            group: Group::Sprite,
            widescreen: false,
            replaces_background: false,
        }
    }

    fn scene(self) -> Scene {
        let sprites: Vec<_> = self.layers.into_iter().flatten().collect();
        // Storyboards that draw the background themselves replace the plain one.
        let background = if self.replaces_background {
            pauses(&sprites)
        } else {
            vec![f32::NEG_INFINITY..f32::INFINITY]
        };
        Scene {
            sprites,
            widescreen: self.widescreen,
            background,
        }
    }

    fn line(&mut self, section: &str, line: &str) {
        let line = match line.find("//") {
            Some(0) => return,
            Some(at) => line[..at].trim_end(),
            None => line,
        };
        if line.trim_start().is_empty() {
            return;
        }
        match section {
            "" => {
                let version = line.strip_prefix("osu file format v");
                self.version = version.and_then(|version| version.trim().parse().ok());
            }
            "General" => {
                if let Some((key, value)) = line.split_once(':')
                    && key.trim() == "WidescreenStoryboard"
                {
                    self.widescreen = value.trim() == "1";
                }
            }
            "Variables" => {
                if let Some((name, value)) = line.split_once('=')
                    && name.starts_with('$')
                    && value.len() <= MAX_VARIABLE
                {
                    self.variables.retain(|(known, _)| known != name);
                    self.variables.push((name.into(), value.into()));
                }
            }
            "Events" if line.contains('$') => {
                let mut line = line.to_owned();
                for (name, value) in &self.variables {
                    if line.len() > MAX_LINE {
                        return;
                    }
                    line = line.replace(name, value);
                }
                self.event(&line);
            }
            "Events" => self.event(line),
            _ => {}
        }
    }

    fn event(&mut self, line: &str) {
        let event = line.trim_start_matches([' ', '_']);
        let depth = line.len() - event.len();
        let mut fields = [""; 10];
        for (field, value) in fields.iter_mut().zip(event.split(',')) {
            *field = value.trim();
        }
        if depth == 0 {
            self.finish_sprite();
            self.sprite = self.sprite(&fields);
            return;
        }
        if self.sprite.is_none() {
            return;
        }
        if depth == 1 {
            self.finish_group();
        }
        match fields[0] {
            "T" => {
                self.finish_group();
                self.group = Group::Trigger;
            }
            "L" => {
                self.finish_group();
                self.group = match (number(fields[1]), fields[2].parse::<i32>()) {
                    (Some(start), Ok(count)) => Group::Loop {
                        start,
                        count: count.max(1) as u32,
                        commands: Vec::new(),
                    },
                    _ => Group::Trigger,
                };
            }
            _ => {
                let Some((property, command)) = command(&fields) else {
                    return;
                };
                match (&mut self.group, &mut self.sprite) {
                    (Group::Sprite, Some((_, sprite))) => sprite.push(property, command),
                    (Group::Loop { commands, .. }, _) => commands.push((property, command)),
                    _ => {}
                }
            }
        }
    }

    fn finish_group(&mut self) {
        let Group::Loop {
            start,
            count,
            commands,
        } = std::mem::take(&mut self.group)
        else {
            return;
        };
        let Some((_, sprite)) = &mut self.sprite else {
            return;
        };
        let times = commands.iter().map(|(_, command)| command);
        let first = times.clone().map(|c| c.start).fold(f32::INFINITY, f32::min);
        let last = times.map(|c| c.end).fold(f32::NEG_INFINITY, f32::max);
        let period = last - first;
        for (property, command) in commands {
            let command = Command {
                start: start + command.start,
                end: start + command.end,
                count: if period > 0.0 { count } else { 1 },
                period,
                ..command
            };
            sprite.push(property, command);
        }
    }

    fn finish_sprite(&mut self) {
        self.finish_group();
        if let Some((layer, sprite)) = self.sprite.take()
            && self.count < MAX_SPRITES
            && let Some(sprite) = sprite.finish()
        {
            self.count += 1;
            self.layers[layer].push(sprite);
        }
    }

    fn sprite(&mut self, fields: &[&str; 10]) -> Option<(usize, Sprite)> {
        let [kind, layer, origin, path, x, y, count, delay, repeat, _] = *fields;
        let animated = match kind {
            "Sprite" | "4" => false,
            "Animation" | "6" => true,
            _ => return None,
        };
        let layer = match layer {
            "Background" | "0" => 0,
            "Pass" | "2" => 1,
            "Foreground" | "3" => 2,
            "Overlay" | "4" => 3,
            // Nobody is playing, so nobody fails.
            _ => return None,
        };
        let origin = match origin {
            "Centre" | "1" => [0.5, 0.5],
            "CentreLeft" | "2" => [0.0, 0.5],
            "TopRight" | "3" => [1.0, 0.0],
            "BottomCentre" | "4" => [0.5, 1.0],
            "TopCentre" | "5" => [0.5, 0.0],
            "CentreRight" | "7" => [1.0, 0.5],
            "BottomLeft" | "8" => [0.0, 1.0],
            "BottomRight" | "9" => [1.0, 1.0],
            _ => [0.0, 0.0],
        };
        let path = path.trim_matches('"').replace("\\\\", "\\");
        let key = filename_key(&path).into_owned();
        // Maps in a directory of their set leave it out.
        let directory = self
            .background
            .as_ref()
            .and_then(|name| name.strip_suffix(&key));
        self.replaces_background |=
            layer == 0 && directory.is_some_and(|name| name.is_empty() || name.ends_with('/'));
        let mut frames = Frames {
            count: 1,
            delay: f32::MAX,
            ..Frames::default()
        };
        if animated {
            frames.count = count.parse().ok().filter(|count| *count > 0)?;
            frames.delay = number(delay)?;
            if self.version.is_some_and(|version| version < 6) {
                // The first versions of osu! counted in frames of 60 Hz, and then some.
                frames.delay = (0.015 * frames.delay).round() * 1.186 * (1000.0 / 60.0);
            }
            frames.delay = frames.delay.max(1.0);
            frames.once = matches!(repeat, "LoopOnce" | "1");
        }
        let id = (key, if animated { frames.count } else { 0 });
        frames.images = match self.frames.get(&id) {
            Some(images) => images.clone(),
            None => {
                let images: Arc<_> = self.find(&id.0, id.1).into();
                self.frames.entry(id).or_insert(images).clone()
            }
        };
        let sprite = Sprite {
            life: f32::INFINITY..f32::NEG_INFINITY,
            frames,
            origin,
            position: [number(x)?, number(y)?],
            ..Sprite::default()
        };
        Some((layer, sprite))
    }

    /// The image with this name, or its frames if there are any.
    fn find(&self, key: &str, frames: u32) -> Vec<Option<u32>> {
        let find = |key: &str| {
            let found = self
                .images
                .binary_search_by(|image| image.name.as_str().cmp(key));
            found.ok().map(|index| index as u32)
        };
        let (stem, extension) = match Path::new(key).extension().and_then(|e| e.to_str()) {
            Some(extension) => key.split_at(key.len() - extension.len() - 1),
            None => (key, ""),
        };
        let find = |stem: &str| match extension {
            "" => find(&format!("{stem}.png")).or_else(|| find(&format!("{stem}.jpg"))),
            _ => find(&format!("{stem}{extension}")),
        };
        if frames == 0 {
            return vec![find(stem)];
        }
        let mut images: Vec<_> = (0..frames.min(MAX_FRAMES))
            .map(|frame| find(&format!("{stem}{frame}")))
            .collect();
        let used = images.iter().rposition(Option::is_some);
        images.truncate(used.map_or(0, |last| last + 1));
        images
    }
}

/// The times in which none of the sprites can be seen, if they are long enough. The first one
/// has no start and the last one no end.
fn pauses(sprites: &[Sprite]) -> Vec<Range<f32>> {
    let mut shown = Vec::new();
    for sprite in sprites {
        sprite.shown(|span| shown.push(span));
    }
    shown.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut pauses = Vec::new();
    let mut end = f32::NEG_INFINITY;
    for span in shown {
        if span.start - end >= MIN_PAUSE {
            pauses.push(end..span.start);
        }
        end = end.max(span.end);
    }
    pauses.push(end..f32::INFINITY);
    pauses
}

fn command(fields: &[&str; 10]) -> Option<(Property, Command<[f32; 3]>)> {
    let [kind, easing, start, end, values @ ..] = fields;
    let (property, size) = match *kind {
        "F" => (Property::Alpha, 1),
        "S" => (Property::Scale, 1),
        "V" => (Property::Stretch, 2),
        "R" => (Property::Rotation, 1),
        "M" => (Property::Move, 2),
        "MX" => (Property::X, 1),
        "MY" => (Property::Y, 1),
        "C" => (Property::Color, 3),
        "P" => match values[0] {
            "H" => (Property::FlipX, 0),
            "V" => (Property::FlipY, 0),
            "A" => (Property::Additive, 0),
            _ => return None,
        },
        _ => return None,
    };
    let mut from = [0.0; 3];
    for (value, text) in from.iter_mut().zip(&values[..size]) {
        *value = number(text)?;
    }
    let mut to = from;
    for (value, text) in to.iter_mut().zip(&values[size..size * 2]) {
        if !text.is_empty() {
            *value = number(text)?;
        }
    }
    let start = number(start)?;
    let end = if end.is_empty() { start } else { number(end)? };
    let command = Command {
        start,
        end: end.max(start),
        from,
        to,
        easing: easing.parse::<i32>().ok()?.try_into().unwrap_or(0),
        count: 1,
        period: 0.0,
    };
    Some((property, command))
}

fn number(text: &str) -> Option<f32> {
    let number = text.parse::<f64>().ok()?;
    (number.abs() <= MAX_NUMBER).then_some(number as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [100.0, 50.0];

    /// Reads the texts as files of one song that has these images and "set/BG.jpg" behind it.
    fn read(texts: &[&str], images: &[&str]) -> Scene {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for (index, text) in texts.iter().enumerate() {
            files.push(dir.path().join(index.to_string()));
            std::fs::write(&files[index], text).unwrap();
        }
        let asset = |name: &&str| Asset {
            name: (*name).into(),
            hash: String::new(),
        };
        let source = Source {
            files,
            images: Arc::new(images.iter().map(asset).collect()),
            background: Some(asset(&"set/BG.jpg")),
            ..Source::default()
        };
        Scene::read(&source, &AtomicBool::new(false))
            .unwrap()
            .unwrap()
    }

    /// What a single sprite with these commands looks like.
    fn sprite(origin: &str, commands: &str) -> Sprite {
        let text = format!("[Events]\nSprite,Pass,{origin},\"a.png\",320,240\n{commands}");
        read(&[&text], &["a.png"]).sprites.remove(0)
    }

    fn quad(sprite: &Sprite, time: f32) -> Option<Quad> {
        sprite.quad(time, |_| Some(SIZE)).map(|(_, quad)| quad)
    }

    /// The top left corner of the picture and the opposite one.
    fn corners(quad: Quad) -> [[f32; 2]; 2] {
        let far = |i: usize| quad.corner[i] + quad.across[i] + quad.down[i];
        [quad.corner, [far(0), far(1)]].map(|corner| corner.map(f32::round))
    }

    #[test]
    fn layers_stack_across_files_and_broken_lines_are_skipped() {
        let map = "osu file format v14\n\n[General]\nWidescreenStoryboard: 1\n\n[Events]\n\
            //Background and Video events\n0,0,\"bg.jpg\",0,0\nVideo,0,\"a.png\"\n\
            Sprite,Foreground,Centre,\"a.png\",0,0\n F,0,0,100,1\n\
            [HitObjects]\nSprite,Pass,Centre,\"a.png\",0,0\n F,0,0,100,1\n";
        let shared = "[Variables]\n$time=0,100\n$image=\"b.png\"\n[Events]\n\
            Sprite,Overlay,Centre,$image,0,0 // comment\n_F,0,$time,1\n\
            4,0,1,\"SB\\c.PNG\",0,0\n F,0,0,100,1\n\
            Sprite,Fail,Centre,\"a.png\",0,0\n F,0,0,100,1\n\
            Sprite,Pass,Centre,\"a.png\",nowhere,0\n F,0,0,100,1\n\
            Sprite,Pass,Centre,\"missing.png\",0,0\n F,0,0,100,1\n\
            Sprite,Pass,Centre,\"a.png\",0,0\n F,0,0,100\n F,0,NaN,100,1\n Q,0,0,100,1\n\
            Sprite,Foreground,Centre,\"b.png\",0,0\n F,0,0,,1\n F,0,50,9,1\n S,99,1,60,1\n";
        let scene = read(&[map, shared], &["a.png", "b.png", "sb/c.png"]);
        let images: Vec<_> = scene
            .sprites
            .iter()
            .map(|s| s.image(0.0).unwrap())
            .collect();
        assert_eq!(images, [2, 0, 1, 1]);
        assert!(scene.widescreen && scene.background(0.0) == 1.0);
        // An end before the start counts as the start.
        assert_eq!(scene.sprites[2].life, 0.0..60.0);
    }

    #[test]
    fn the_background_hides_behind_storyboards_that_draw_it_themselves() {
        let background = |sprite: &str, times: &[f32]| {
            let text = format!("[Events]\n{sprite},0,0\n F,0,20000,30000,1\n F,0,31000,,0");
            let scene = read(&[&text], &["bg.jpg", "g.jpg", "sb/bg.jpg"]);
            times
                .iter()
                .map(|time| scene.background(*time))
                .collect::<Vec<_>>()
        };
        for other in [
            "Sprite,Foreground,Centre,\"bg.jpg\"",
            "Sprite,Background,Centre,\"g.jpg\"",
            "Sprite,Background,Centre,\"sb/bg.jpg\"",
        ] {
            assert_eq!(background(other, &[0.0, 25000.0]), [1.0, 1.0], "{other}");
        }
        // It fades out before the first sprite and back in after the last one.
        assert_eq!(
            background(
                "Sprite,Background,Centre,\"bg.JPG\"",
                &[0.0, 19500.0, 20000.0, 30900.0, 31250.0, 32000.0, 9e6]
            ),
            [1.0, 0.5, 0.0, 0.0, 0.25, 1.0, 1.0]
        );
    }

    #[test]
    fn only_long_pauses_bring_the_background_back() {
        let pauses = |sprites: &[&str]| {
            let sprites: Vec<_> = sprites.iter().map(|text| sprite("Centre", text)).collect();
            let all = pauses(&sprites);
            assert_eq!(all[0].start, f32::NEG_INFINITY);
            assert_eq!(all.last().unwrap().end, f32::INFINITY);
            all.iter().map(|pause| pause.end).collect::<Vec<_>>()
        };
        let end = f32::INFINITY;
        assert_eq!(pauses(&[" S,0,0,9000,1"]), [0.0, end]);
        // Sprites stay alive while they are invisible.
        let gap = " F,0,1000,2000,1,0\n F,0,9000,10000,0,1\n F,0,11000,12000,1";
        assert_eq!(pauses(&[gap]), [1000.0, 9000.0, end]);
        assert_eq!(pauses(&[" F,0,1000,2000,1\n F,0,9000,,0"]), [1000.0, end]);
        // Another one fills it, or leaves too little.
        assert_eq!(pauses(&[gap, " F,0,0,8000,1"]), [0.0, end]);
        assert_eq!(pauses(&[gap, " F,0,4000,5000,1"]), [1000.0, end]);
        // Loops count as visible, whatever they do in between.
        let looped = " L,1000,10\n  F,0,0,1000,1,0\n  F,0,7000,8000,0";
        assert_eq!(pauses(&[looped]), [1000.0, end]);
    }

    #[test]
    fn variables_cannot_grow_without_end() {
        let mut text = String::from("[Variables]\n");
        for index in 0..60 {
            text += &format!("$v{index}x=$v{0}x$v{0}x\n", index + 1);
        }
        text += "[Events]\n$v0x\nSprite,Pass,Centre,\"a.png\",0,0\n F,0,0,100,1\n";
        assert_eq!(read(&[&text], &["a.png"]).sprites.len(), 1);
    }

    #[test]
    fn sprites_live_from_their_first_visible_command_to_the_last() {
        let life = |commands| sprite("Centre", commands).life;
        assert_eq!(life(" S,0,100,200,1\n F,0,300,400,1,0"), 100.0..400.0);
        // This one only waits until it fades in.
        assert_eq!(
            life(" S,0,0,200,1\n F,0,50,,0\n F,0,300,400,0,1\n F,0,900,1000,1,0"),
            300.0..1000.0
        );
        // Loops count from their start and include every repetition.
        assert_eq!(
            life(" L,1000,3\n  F,0,100,200,1\n  F,0,200,300,0"),
            1100.0..1700.0
        );
        assert_eq!(life(" L,1000,0\n  F,0,0,100,1"), 1000.0..1100.0);
        // What waits for hit sounds never happens here.
        assert_eq!(
            life(" F,0,0,100,1\n T,HitSoundClap,0,9000\n  F,0,0,5000,1\n S,0,0,150,1"),
            0.0..150.0
        );
        let shown = sprite("Centre", " F,0,100,200,1");
        assert_eq!(
            [99.0, 100.0, 199.0, 200.0].map(|time| quad(&shown, time).is_some()),
            [false, true, true, false]
        );
    }

    #[test]
    fn commands_move_turn_and_flip_the_picture() {
        let at = |origin, commands: &str| {
            let commands = format!(" F,0,0,100,1\n{commands}");
            corners(quad(&sprite(origin, &commands), 50.0).unwrap())
        };
        assert_eq!(at("Centre", ""), [[270.0, 215.0], [370.0, 265.0]]);
        assert_eq!(at("TopLeft", ""), [[320.0, 240.0], [420.0, 290.0]]);
        assert_eq!(at("BottomRight", ""), [[220.0, 190.0], [320.0, 240.0]]);
        assert_eq!(
            at("TopLeft", " M,0,0,100,0,0,20,40"),
            [[10.0, 20.0], [110.0, 70.0]]
        );
        assert_eq!(
            at("TopLeft", " MX,0,0,,5\n S,0,0,100,1,3\n V,0,0,,1,0.5"),
            [[5.0, 240.0], [205.0, 290.0]]
        );
        // A quarter turn clockwise.
        assert_eq!(
            at("TopLeft", " R,0,0,,1.5707963"),
            [[320.0, 240.0], [270.0, 340.0]]
        );
        // Flips keep the place, whether they come from a parameter or a negative stretch.
        let flipped = [[420.0, 240.0], [320.0, 290.0]];
        assert_eq!(at("TopLeft", " P,0,0,,H"), flipped);
        assert_eq!(at("TopLeft", " V,0,0,,-1,1"), flipped);
        assert_eq!(at("TopLeft", " V,0,0,,-1,1\n P,0,0,,H"), at("TopLeft", ""));
        assert_eq!(
            at("TopLeft", " P,0,0,100,V"),
            [[320.0, 290.0], [420.0, 240.0]]
        );
        assert_eq!(at("TopLeft", " P,0,0,40,V"), at("TopLeft", ""));
        // A negative scale turns around the origin instead.
        assert_eq!(
            at("TopLeft", " S,0,0,,-1"),
            [[320.0, 240.0], [220.0, 190.0]]
        );
    }

    #[test]
    fn colors_are_premultiplied_and_bright_values_flicker() {
        let color = |commands| quad(&sprite("Centre", commands), 50.0).map(|quad| quad.color);
        assert_eq!(
            color(" F,0,0,100,0.5\n C,0,0,,255,0,51"),
            Some([0.5, 0.0, 0.1, 0.5])
        );
        assert_eq!(
            color(" F,0,0,100,0.5\n P,0,0,,A"),
            Some([0.5, 0.5, 0.5, 0.0])
        );
        assert_eq!(color(" F,0,0,100,1,2"), Some([0.5; 4]));
        assert_eq!(color(" F,0,0,100,1"), Some([1.0; 4]));
        assert_eq!(color(" F,0,0,100,2"), None);
    }

    #[test]
    fn animations_step_through_their_images() {
        let read = |version: &str, line: &str| {
            let text = format!("{version}\n[Events]\n{line}\n F,0,1000,2000,1");
            let images = ["a.b0.png", "a.b1.png", "a.b3.png", "plain.jpg"];
            read(&[&text], &images).sprites.remove(0)
        };
        let images = |sprite: &Sprite, times: [f32; 6]| times.map(|time| sprite.image(time));
        let times = [1000.0, 1100.0, 1200.0, 1300.0, 1400.0, 1900.0];
        // Every fifth frame is missing at the end, and the third in between.
        let looped = read("", "Animation,Pass,Centre,\"a.b.png\",0,0,5,100");
        let shown = [Some(0), Some(1), None, Some(2), None, None];
        assert_eq!(images(&looped, times), shown);
        assert_eq!(looped.image(1500.0), Some(0));
        let once = read("", "Animation,Pass,Centre,\"a.b.png\",0,0,2,100,LoopOnce");
        let shown = [Some(0), Some(1), Some(1), Some(1), Some(1), Some(1)];
        assert_eq!(images(&once, times), shown);
        // Old maps count in frames of their own.
        let old = read("osu file format v5", "6,2,1,\"a.b.png\",0,0,4,100");
        assert!((old.frames.delay - 39.53).abs() < 0.01);
        let plain = read("", "Sprite,Pass,Centre,\"plain\",0,0");
        assert_eq!(plain.image(1500.0), Some(3));

        let ahead = |sprite: &Sprite, span: Range<f32>| {
            let mut images = Vec::new();
            sprite.images(&span, |image, start| images.push((image, start)));
            images
        };
        assert_eq!(ahead(&looped, 0.0..1150.0), [(0, 1000.0), (1, 1100.0)]);
        assert_eq!(
            ahead(&looped, 1350.0..9000.0),
            [(2, 1350.0), (0, 1500.0), (1, 1600.0)]
        );
        assert_eq!(ahead(&plain, 1200.0..1300.0), [(3, 1200.0)]);
        assert_eq!(ahead(&plain, 2000.0..3000.0), []);
    }

    #[test]
    fn reading_stops_when_nobody_waits_for_it() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let source = Source {
            files: vec![file.path().into()],
            ..Source::default()
        };
        let read = |cancelled| Scene::read(&source, &AtomicBool::new(cancelled)).unwrap();
        assert!(read(true).is_none() && read(false).is_some());
    }
}
