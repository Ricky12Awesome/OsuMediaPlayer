use super::norm;
use crate::model::{Map, SearchText, Song};
use chrono::{DateTime, Duration, Months, NaiveDate, Utc};
use regex::Regex;
use std::sync::LazyLock;

type Filter<T> = Box<dyn Fn(&T) -> bool>;

#[derive(Default)]
pub(super) struct Search {
    terms: Vec<String>,
    songs: Vec<Filter<Song>>,
    maps: Vec<Filter<Map>>,
}

#[derive(Clone, Copy)]
enum Operator {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Operator {
    fn equality(self) -> bool {
        matches!(self, Self::Equal | Self::NotEqual)
    }

    fn test<T: PartialOrd>(self, actual: T, expected: T) -> bool {
        match self {
            Self::Equal => actual == expected,
            Self::NotEqual => actual != expected,
            Self::Less => actual < expected,
            Self::LessEqual => actual <= expected,
            Self::Greater => actual > expected,
            Self::GreaterEqual => actual >= expected,
        }
    }
}

fn unquote(value: &str) -> &str {
    let value = value.strip_prefix('"').unwrap_or(value);
    value.strip_suffix('"').unwrap_or(value)
}

static TOKENS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:[^\s"\x{FEFF}]|"[^"]*")+"#).unwrap());
static OPERATOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z]+)(<=|>=|!=|=|:|<|>)([^\r\n\x{2028}\x{2029}]*)$").unwrap()
});
static DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{4})(?:-([0-9]{2})(?:-([0-9]{2}))?)?$").unwrap());
static ELAPSED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:([0-9]+)y)?(?:([0-9]+)M)?(?:([0-9]+)d)?(?:([0-9]+)h)?(?:([0-9]+)m)?(?:([0-9]+)s)?$",
    )
    .unwrap()
});

fn date_range(value: &str) -> Option<(i64, i64)> {
    let parts = DATE.captures(value)?;
    let year = parts[1].parse().ok()?;
    if year < 100 {
        return None;
    }
    let month = parts
        .get(2)
        .map_or("01", |part| part.as_str())
        .parse()
        .ok()?;
    let day = parts
        .get(3)
        .map_or("01", |part| part.as_str())
        .parse()
        .ok()?;
    let start = NaiveDate::from_ymd_opt(year, month, day)?;
    let end = if parts.get(3).is_some() {
        start.succ_opt()?
    } else {
        start.checked_add_months(Months::new(if parts.get(2).is_some() { 1 } else { 12 }))?
    };
    let millis = |date: NaiveDate| {
        date.and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis()
    };
    Some((millis(start), millis(end)))
}

fn elapsed(value: &str, now: DateTime<Utc>) -> Option<f64> {
    let parts = ELAPSED.captures(value)?;
    if value.is_empty() {
        return None;
    }
    let unit = |index| {
        parts
            .get(index)
            .map_or("0", |part| part.as_str())
            .parse::<i64>()
            .ok()
    };
    let months = unit(1)?.checked_mul(12)?.checked_add(unit(2)?)?;
    let seconds = unit(3)?
        .checked_mul(86_400)?
        .checked_add(unit(4)?.checked_mul(3_600)?)?
        .checked_add(unit(5)?.checked_mul(60)?)?
        .checked_add(unit(6)?)?;
    let past = now
        .checked_sub_months(Months::new(months.try_into().ok()?))?
        .checked_sub_signed(Duration::try_seconds(seconds)?)?;
    Some((now - past).num_milliseconds() as f64)
}

fn status(value: &str) -> Option<i64> {
    Some(match value {
        "r" | "ranked" => 1,
        "a" | "approved" => 2,
        "p" | "pending" => 0,
        "n" | "notsubmitted" => -4,
        "u" | "unknown" => -3,
        "l" | "loved" => 4,
        _ => return None,
    })
}

fn number(value: &str) -> Option<f64> {
    let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let parsed = match value.as_bytes() {
        [] => return None,
        [b'0', prefix, rest @ ..] if matches!(prefix, b'x' | b'X' | b'o' | b'O' | b'b' | b'B') => {
            let radix = match prefix.to_ascii_lowercase() {
                b'x' => 16,
                b'o' => 8,
                _ => 2,
            };
            if rest.is_empty() {
                return None;
            }
            rest.iter().try_fold(0.0, |number, &digit| {
                Some(number * f64::from(radix) + f64::from(char::from(digit).to_digit(radix)?))
            })?
        }
        _ => value.parse().ok()?,
    };
    (parsed.is_finite() && parsed >= 0.0).then_some(parsed)
}

impl Search {
    pub(super) fn parse(input: &str, now: DateTime<Utc>) -> Self {
        let mut search = Self::default();
        for token in TOKENS.find_iter(input).map(|token| token.as_str()) {
            let Some(parts) = OPERATOR.captures(token) else {
                search.terms.push(norm(unquote(token)).into_owned());
                continue;
            };
            let op = match &parts[2] {
                "=" | ":" => Operator::Equal,
                "!=" => Operator::NotEqual,
                "<" => Operator::Less,
                "<=" => Operator::LessEqual,
                ">" => Operator::Greater,
                ">=" => Operator::GreaterEqual,
                _ => unreachable!(),
            };
            if search
                .add_filter(&parts[1].to_ascii_lowercase(), op, unquote(&parts[3]), now)
                .is_none()
            {
                search.terms.push(norm(token).into_owned());
            }
        }
        search
    }

    fn add_filter(
        &mut self,
        name: &str,
        op: Operator,
        value: &str,
        now: DateTime<Utc>,
    ) -> Option<()> {
        let negate = matches!(op, Operator::NotEqual);
        match name {
            "title" | "artist" | "source" | "tag" if op.equality() && !value.is_empty() => {
                let expected = norm(value).into_owned();
                if name == "tag" {
                    self.maps.push(Box::new(move |map| {
                        map.user_tags.iter().any(|tag| norm(tag) == expected) != negate
                    }));
                } else {
                    let fields: fn(&Song) -> (&str, Option<&str>) = match name {
                        "title" => |song| (&song.title, song.title_unicode.as_deref()),
                        "artist" => |song| (&song.artist, song.artist_unicode.as_deref()),
                        _ => |song| (&song.source, None),
                    };
                    self.songs.push(Box::new(move |song| {
                        let (primary, alternate) = fields(song);
                        (norm(primary).contains(&expected)
                            || alternate.is_some_and(|value| norm(value).contains(&expected)))
                            != negate
                    }));
                }
            }
            "diff" | "difficulty" if op.equality() && !value.is_empty() => {
                let expected = norm(value).into_owned();
                self.maps.push(Box::new(move |map| {
                    norm(&map.name).contains(&expected) != negate
                }));
            }
            "star" | "stars" | "sr" => {
                let expected = number(value)?;
                // Compare what the map list shows, which is rounded.
                self.maps.push(Box::new(move |map| {
                    op.test((map.stars * 100.).round() / 100., expected)
                }));
            }
            "unplayed" if value.is_empty() => {
                self.maps.push(Box::new(|map| map.last_played_at == 0))
            }
            "played" => {
                let expected = match value.to_ascii_lowercase().as_str() {
                    "yes" | "true" | "1" => true,
                    "no" | "false" | "0" => false,
                    _ => return None,
                } != negate;
                self.maps
                    .push(Box::new(move |map| (map.last_played_at > 0) == expected));
            }
            "bpm" | "length" => {
                let expected = number(value)?;
                let bpm = name == "bpm";
                self.maps.push(Box::new(move |map| {
                    op.test(if bpm { map.bpm } else { map.duration }, expected)
                }));
            }
            "lastplayed" => {
                let expected = elapsed(value, now)?;
                let now = now.timestamp_millis() as f64;
                self.maps.push(Box::new(move |map| {
                    let age = if map.last_played_at == 0 {
                        f64::INFINITY
                    } else {
                        now - map.last_played_at as f64
                    };
                    op.test(age, expected)
                }));
            }
            "created" | "submitted" | "ranked" => {
                let (start, end) = date_range(value)?;
                let ranked = name == "ranked";
                self.songs.push(Box::new(move |song| {
                    let date = if ranked {
                        song.date_ranked_at
                    } else {
                        song.date_submitted_at
                    };
                    date != 0
                        && match op {
                            Operator::Equal => (start..end).contains(&date),
                            Operator::NotEqual => !(start..end).contains(&date),
                            Operator::Less => date < start,
                            Operator::LessEqual => date < end,
                            Operator::Greater => date >= end,
                            Operator::GreaterEqual => date >= start,
                        }
                }));
            }
            "status" => {
                let selected = value
                    .to_ascii_lowercase()
                    .split(',')
                    .map(status)
                    .collect::<Option<Vec<_>>>()?;
                if op.equality() {
                    self.maps.push(Box::new(move |map| {
                        selected.contains(&map.status) != negate
                    }));
                } else if selected.len() == 1 {
                    let expected = selected[0];
                    self.maps
                        .push(Box::new(move |map| op.test(map.status, expected)));
                } else {
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }

    pub(super) fn matches(&self, song: &Song) -> bool {
        self.songs.iter().all(|filter| filter(song))
            && (self.terms.is_empty() && self.maps.is_empty() || self.maps(song).next().is_some())
    }

    /// The positions of the maps that match everything the song itself doesn't.
    pub(super) fn maps<'a>(&'a self, song: &'a Song) -> impl Iterator<Item = usize> + 'a {
        let text = song.search_text.get_or_init(|| SearchText {
            song: text(song),
            maps: song
                .maps
                .iter()
                .map(|map| norm(&map.name).into_owned())
                .collect(),
        });
        let named: Vec<_> = self
            .terms
            .iter()
            .filter(|term| !text.song.contains(*term))
            .collect();
        let matches = move |&at: &usize| {
            named.iter().all(|term| text.maps[at].contains(*term))
                && self.maps.iter().all(|filter| filter(&song.maps[at]))
        };
        (0..song.maps.len()).filter(matches)
    }
}

// Joined because a quoted phrase may span fields. Normalizing them one by one is faster, as
// most are plain ASCII even when another field of the song is not.
fn text(song: &Song) -> String {
    let title = song.title_unicode.as_deref().unwrap_or("");
    let artist = song.artist_unicode.as_deref().unwrap_or("");
    [&song.title, title, &song.artist, artist, &song.source]
        .into_iter()
        .chain(song.tags.iter().map(String::as_str))
        .chain(song.collections.iter().map(String::as_str))
        .map(norm)
        .collect::<Vec<_>>()
        .join(" ")
}
