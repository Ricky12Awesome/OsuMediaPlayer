//! The commands that change one property of a sprite over time.
use std::f32::consts::{PI, TAU};

/// A property that can lie between two values.
pub(super) trait Value: Copy {
    fn mix(self, to: Self, amount: f32) -> Self;
}

impl Value for f32 {
    fn mix(self, to: Self, amount: f32) -> Self {
        self + (to - self) * amount
    }
}

impl<const N: usize> Value for [f32; N] {
    fn mix(self, to: Self, amount: f32) -> Self {
        std::array::from_fn(|i| self[i].mix(to[i], amount))
    }
}

impl Value for () {
    fn mix(self, (): Self, _: f32) {}
}

/// Times are in milliseconds. They fit the songs of several hours without losing precision
/// that anyone could see.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Command<T> {
    pub start: f32,
    pub end: f32,
    pub from: T,
    pub to: T,
    pub easing: u8,
    /// How often a loop plays it, and how long after the last time.
    pub count: u32,
    pub period: f32,
}

impl<T: Value> Command<T> {
    pub fn map<U>(self, value: impl Fn(T) -> U) -> Command<U> {
        Command {
            start: self.start,
            end: self.end,
            from: value(self.from),
            to: value(self.to),
            easing: self.easing,
            count: self.count,
            period: self.period,
        }
    }

    /// When it last started before `time`. Loops can repeat far too often to list each time.
    fn started(&self, time: f32) -> f32 {
        if self.count <= 1 || self.period <= 0.0 {
            return self.start;
        }
        let round = ((time - self.start) / self.period).floor();
        self.start + round.clamp(0.0, (self.count - 1) as f32) * self.period
    }

    fn value(&self, elapsed: f32) -> T {
        let duration = self.end - self.start;
        if elapsed >= duration {
            self.to
        } else {
            self.from
                .mix(self.to, ease(self.easing, elapsed / duration))
        }
    }

    pub fn last_end(&self) -> f32 {
        self.end + self.count.saturating_sub(1) as f32 * self.period
    }
}

#[derive(Clone, Debug)]
pub(super) struct Timeline<T> {
    /// The looped commands, then the others, each by their start.
    commands: Vec<Command<T>>,
    looped: usize,
}

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            looped: 0,
        }
    }
}

impl<T: Value> Timeline<T> {
    /// Call `sort` after the last one.
    pub fn push(&mut self, command: Command<T>) {
        self.commands.push(command);
    }

    pub fn sort(&mut self) {
        self.commands.sort_by(|a, b| {
            (a.count <= 1)
                .cmp(&(b.count <= 1))
                .then(a.start.total_cmp(&b.start))
                .then(a.end.total_cmp(&b.end))
        });
        self.looped = self.commands.partition_point(|command| command.count > 1);
        self.commands.shrink_to_fit();
    }

    pub fn commands(&self) -> &[Command<T>] {
        &self.commands
    }

    pub fn first(&self) -> Option<&Command<T>> {
        let (looped, others) = self.commands.split_at(self.looped);
        let first = [looped.first(), others.first()];
        first
            .into_iter()
            .flatten()
            .min_by(|a, b| a.start.total_cmp(&b.start))
    }

    /// The command that started last and for how long it has run. It keeps its effect after
    /// its end, until another one starts.
    fn latest(&self, time: f32) -> Option<(&Command<T>, f32)> {
        let (looped, others) = self.commands.split_at(self.looped);
        let next = others.partition_point(|command| command.start <= time);
        let looped = looped.iter().take_while(|command| command.start <= time);
        others[..next]
            .last()
            .into_iter()
            .chain(looped)
            .map(|command| (command, time - command.started(time)))
            .reduce(|a, b| if b.1 <= a.1 { b } else { a })
    }

    /// Before its first command, a property already has the value that the command starts from.
    pub fn at(&self, time: f32) -> Option<T> {
        match self.latest(time) {
            Some((command, elapsed)) => Some(command.value(elapsed)),
            None => self.first().map(|command| command.from),
        }
    }
}

impl Timeline<()> {
    /// Commands without a duration are for the sprite's whole life.
    pub fn active(&self, time: f32) -> bool {
        match self.latest(time) {
            Some((command, elapsed)) => {
                command.start == command.end || elapsed < command.end - command.start
            }
            None => self
                .first()
                .is_some_and(|command| command.start == command.end),
        }
    }
}

/// The curves of osu!'s easing numbers. Unknown ones are linear.
fn ease(easing: u8, t: f32) -> f32 {
    #[derive(Clone, Copy)]
    enum Side {
        In,
        Out,
        Both,
    }
    use Side::{Both, In, Out};
    let side = |first| [In, Out, Both][usize::from(easing - first)];
    let (curve, side): (fn(f32) -> f32, _) = match easing {
        1 => (|t| t * t, Out),
        2 => (|t| t * t, In),
        3..=5 => (|t| t * t, side(3)),
        6..=8 => (|t| t.powi(3), side(6)),
        9..=11 => (|t| t.powi(4), side(9)),
        12..=14 => (|t| t.powi(5), side(12)),
        15..=17 => (|t| 1.0 - (t * PI / 2.0).cos(), side(15)),
        18..=20 => (|t| (10.0 * (t - 1.0)).exp2(), side(18)),
        21..=23 => (|t| 1.0 - (1.0 - t * t).max(0.0).sqrt(), side(21)),
        24 => (|t| elastic(t, 1.0, 0.3), In),
        25 => (|t| elastic(t, 1.0, 0.3), Out),
        26 => (|t| elastic(t, 0.5, 0.3), Out),
        27 => (|t| elastic(t, 0.25, 0.3), Out),
        28 => (|t| elastic(t, 1.0, 0.45), Both),
        29 => (|t| back(t, 1.70158), In),
        30 => (|t| back(t, 1.70158), Out),
        31 => (|t| back(t, 1.70158 * 1.525), Both),
        32..=34 => (bounce, side(32)),
        35 => (|t| t.powi(11), Out),
        _ => return t,
    };
    match side {
        In => curve(t),
        Out => 1.0 - curve(1.0 - t),
        Both if t < 0.5 => curve(2.0 * t) / 2.0,
        Both => 1.0 - curve(2.0 - 2.0 * t) / 2.0,
    }
}

/// `speed` slows the swinging down without changing how fast it settles.
fn elastic(t: f32, speed: f32, period: f32) -> f32 {
    let rest = 1.0 - t;
    -(-10.0 * rest).exp2() * ((speed * rest - period / 4.0) * TAU / period).sin()
}

fn back(t: f32, overshoot: f32) -> f32 {
    t * t * ((overshoot + 1.0) * t - overshoot)
}

fn bounce(t: f32) -> f32 {
    let t = (1.0 - t) * 2.75;
    let (center, height) = match t {
        ..1.0 => (0.0, 0.0),
        ..2.0 => (1.5, 0.75),
        ..2.5 => (2.25, 0.9375),
        _ => (2.625, 0.984375),
    };
    1.0 - (t - center) * (t - center) - height
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(start: f32, end: f32, from: f32, to: f32) -> Command<f32> {
        Command {
            start,
            end,
            from,
            to,
            easing: 0,
            count: 1,
            period: 0.0,
        }
    }

    fn timeline<T: Value>(commands: impl IntoIterator<Item = Command<T>>) -> Timeline<T> {
        let mut timeline = Timeline::default();
        commands.into_iter().for_each(|c| timeline.push(c));
        timeline.sort();
        timeline
    }

    #[test]
    fn values_hold_before_between_and_after_commands() {
        let values = timeline([
            command(300.0, 400.0, 5.0, 9.0),
            command(100.0, 200.0, 1.0, 2.0),
        ]);
        for (time, expected) in [
            (0.0, 1.0),
            (100.0, 1.0),
            (150.0, 1.5),
            (250.0, 2.0),
            (300.0, 5.0),
            (350.0, 7.0),
            (900.0, 9.0),
        ] {
            assert_eq!(values.at(time), Some(expected), "{time}");
        }
        assert_eq!(Timeline::<f32>::default().at(0.0), None);
        // One that starts during another takes over for good.
        let values = timeline([
            command(0.0, 1000.0, 0.0, 8.0),
            command(500.0, 500.0, 3.0, 3.0),
        ]);
        assert_eq!((values.at(250.0), values.at(700.0)), (Some(2.0), Some(3.0)));
    }

    #[test]
    fn loops_repeat_without_being_written_out() {
        let blink = |start, end, from, to| Command {
            count: u32::MAX,
            period: 100.0,
            ..command(start, end, from, to)
        };
        let values = timeline([
            blink(1000.0, 1050.0, 0.0, 1.0),
            blink(1050.0, 1100.0, 1.0, 0.0),
        ]);
        assert_eq!(values.at(0.0), Some(0.0));
        for round in [0.0, 1.0, 5000.0] {
            let start = 1000.0 + round * 100.0;
            assert_eq!(values.at(start + 25.0), Some(0.5), "{round}");
            assert_eq!(values.at(start + 50.0), Some(1.0), "{round}");
            assert_eq!(values.at(start + 75.0), Some(0.5), "{round}");
        }
        // The last round keeps its final value, and the loop yields to whatever starts later.
        let twice = Command {
            count: 2,
            ..blink(0.0, 50.0, 0.0, 1.0)
        };
        assert_eq!(timeline([twice]).at(170.0), Some(1.0));
        assert_eq!(twice.last_end(), 150.0);
        let values = timeline([twice, command(120.0, 130.0, 7.0, 8.0)]);
        assert_eq!((values.at(110.0), values.at(125.0)), (Some(0.2), Some(7.5)));
    }

    #[test]
    fn switches_last_for_their_duration_or_the_whole_life() {
        let switch = |start, end| Command {
            start,
            end,
            from: (),
            to: (),
            easing: 0,
            count: 1,
            period: 0.0,
        };
        let permanent = timeline([switch(100.0, 100.0)]);
        assert!(permanent.active(0.0) && permanent.active(1000.0));
        let limited = timeline([switch(100.0, 200.0)]);
        assert_eq!(
            [0.0, 100.0, 199.0, 200.0].map(|time| limited.active(time)),
            [false, true, true, false]
        );
        assert!(!Timeline::default().active(0.0));
    }

    #[test]
    fn every_easing_starts_and_ends_in_place() {
        for easing in 0..=u8::MAX {
            let (start, end) = (ease(easing, 0.0), ease(easing, 1.0));
            assert!(start.abs() < 0.002, "{easing} starts at {start}");
            assert!((end - 1.0).abs() < 0.002, "{easing} ends at {end}");
            let steps = (0..=100).map(|i| ease(easing, i as f32 / 100.0));
            assert!(
                steps.clone().all(|v| (-0.5..1.5).contains(&v)),
                "{easing} leaves its range"
            );
            let steps: Vec<_> = steps.collect();
            let jump = steps.windows(2).map(|w| (w[1] - w[0]).abs());
            assert!(jump.fold(0.0, f32::max) < 0.2, "{easing} jumps");
        }
        for (easing, t, expected) in [
            (1, 0.25, 0.4375),
            (2, 0.25, 0.0625),
            (5, 0.25, 0.125),
            (16, 0.25, 0.382_683),
            (25, 0.15, 1.353_553),
            (31, 0.25, -0.099_682),
            (33, 0.5, 0.765_625),
        ] {
            let value = ease(easing, t);
            assert!((value - expected).abs() < 0.001, "{easing} gives {value}");
        }
    }
}
