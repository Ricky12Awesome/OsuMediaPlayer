use crate::{model::Song, prefs::Sort};
use std::borrow::{Borrow, Cow};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Query {
    pub search: String,
    pub collection: String,
    pub tags: Vec<String>,
    pub tag_all: bool,
    pub sort: Sort,
    pub descending: bool,
    pub favorites: Option<HashSet<String>>,
}

mod search;

pub(crate) fn norm(value: &str) -> String {
    if value.is_ascii() {
        return value.to_ascii_lowercase();
    }
    value.nfkc().collect::<String>().to_lowercase()
}

fn sort_text(value: &str) -> Cow<'_, str> {
    if value.is_ascii() {
        return if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
            Cow::Owned(value.to_ascii_lowercase())
        } else {
            Cow::Borrowed(value)
        };
    }
    let lower = norm(value);
    Cow::Owned(
        lower
            .nfd()
            .filter(|&ch| !unicode_normalization::char::is_combining_mark(ch))
            .collect(),
    )
}

pub(crate) fn compare_names(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() && !a.bytes().chain(b.bytes()).any(|ch| ch.is_ascii_uppercase())
    {
        return natural_cmp(a, b);
    }
    natural_cmp(&sort_text(a), &sort_text(b))
}

fn natural_cmp(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.as_bytes(), right.as_bytes());
    while let (Some(&a), Some(&b)) = (left.first(), right.first()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let a_end = left.iter().copied().take_while(u8::is_ascii_digit).count();
            let b_end = right.iter().copied().take_while(u8::is_ascii_digit).count();
            let a_digits = &left[left[..a_end]
                .iter()
                .take_while(|&&digit| digit == b'0')
                .count()..a_end];
            let b_digits = &right[right[..b_end]
                .iter()
                .take_while(|&&digit| digit == b'0')
                .count()..b_end];
            let order = a_digits
                .len()
                .cmp(&b_digits.len())
                .then_with(|| a_digits.cmp(b_digits));
            if order != Ordering::Equal {
                return order;
            }
            left = &left[a_end..];
            right = &right[b_end..];
        } else {
            if a != b {
                return a.cmp(&b);
            }
            left = &left[1..];
            right = &right[1..];
        }
    }
    left.cmp(right)
}

pub fn facets(songs: &[impl Borrow<Song>], collections: bool) -> Vec<(String, usize)> {
    let mut positions = HashMap::new();
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for song in songs {
        let song = song.borrow();
        let values = if collections {
            &song.collections
        } else {
            &song.tags
        };
        for value in values {
            let position = *positions.entry(value.as_str()).or_insert_with(|| {
                counts.push((value, 0));
                counts.len() - 1
            });
            counts[position].1 += 1;
        }
    }
    let mut keyed: Vec<_> = counts
        .into_iter()
        .map(|(name, count)| (sort_text(name), name, count))
        .collect();
    keyed.sort_by(|(a_key, _, a_count), (b_key, _, b_count)| {
        let count_order = if collections {
            Ordering::Equal
        } else {
            b_count.cmp(a_count)
        };
        count_order.then_with(|| natural_cmp(a_key, b_key))
    });
    keyed
        .into_iter()
        .map(|(_, name, count)| (name.to_owned(), count))
        .collect()
}

enum SortValue<'a> {
    Text(Cow<'a, str>),
    Date(i64),
    Number(f64),
}

impl SortValue<'_> {
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) => natural_cmp(left, right),
            (Self::Date(left), Self::Date(right)) => left.cmp(right),
            (Self::Number(left), Self::Number(right)) => left
                .partial_cmp(right)
                .unwrap_or_else(|| left.total_cmp(right)),
            _ => unreachable!("sort values for a query have the same type"),
        }
    }
}

fn sort_value(song: &Song, sort: Sort) -> SortValue<'_> {
    if let Some(keys) = &song.realm_order {
        match sort {
            Sort::Duration => {
                return SortValue::Number(
                    song.beatmap_search
                        .iter()
                        .map(|map| map.duration)
                        .reduce(f64::min)
                        .unwrap_or(song.duration),
                );
            }
            Sort::Bpm => {
                return SortValue::Number(
                    song.beatmap_search
                        .iter()
                        .map(|map| map.bpm)
                        .reduce(f64::min)
                        .unwrap_or(song.bpm),
                );
            }
            Sort::Tags => return SortValue::Text(sort_text(&keys.tags)),
            Sort::Stars => return SortValue::Number(keys.stars),
            Sort::Added => return SortValue::Date(keys.added),
            _ => {}
        }
    }
    match sort {
        Sort::Artist => SortValue::Text(sort_text(&song.artist)),
        Sort::Collection => SortValue::Text(sort_text(
            song.collections.first().map_or("", String::as_str),
        )),
        Sort::Tags => SortValue::Text(Cow::Owned(sort_text(&song.tags.join(" ")).into_owned())),
        Sort::Added => SortValue::Date(song.added_at),
        Sort::DateAdded => SortValue::Date(song.date_added_at),
        Sort::DateSubmitted => SortValue::Date(song.date_submitted_at),
        Sort::DateRanked => SortValue::Date(song.date_ranked_at),
        Sort::LastPlayed => SortValue::Date(song.last_played_at),
        Sort::Bpm => SortValue::Number(song.bpm),
        Sort::Duration => SortValue::Number(song.duration),
        Sort::Stars => SortValue::Number(song.stars),
        Sort::Title => SortValue::Text(sort_text(
            song.title_unicode
                .as_deref()
                .filter(|title| !title.is_empty())
                .unwrap_or(&song.title),
        )),
    }
}

pub fn collection_facets(songs: &[impl Borrow<Song>], names: Vec<String>) -> Vec<(String, usize)> {
    let mut counts: HashMap<_, usize> = HashMap::new();
    for song in songs {
        let song = song.borrow();
        for name in &song.collections {
            *counts.entry(name.as_str()).or_default() += 1;
        }
    }
    names
        .into_iter()
        .map(|name| {
            let count = counts.get(name.as_str()).copied().unwrap_or(0);
            (name, count)
        })
        .collect()
}

pub fn query(songs: &[impl Borrow<Song>], options: &Query) -> Vec<usize> {
    // Bound the search to 1,000 UTF-16 code units.
    let mut remaining = 1000;
    let end = options
        .search
        .char_indices()
        .find_map(|(index, ch)| {
            remaining -= ch.len_utf16() as i32;
            (remaining < 0).then_some(index)
        })
        .unwrap_or(options.search.len());
    let search = search::Search::parse(&options.search[..end], chrono::Utc::now());
    let collection = norm(&options.collection);
    let tags: HashSet<_> = options
        .tags
        .iter()
        .map(|tag| norm(tag))
        .filter(|tag| !tag.is_empty())
        .collect();
    // The C++ transaction enumerates maps in Realm title order. Stable filtering
    // preserves that order, including ties and missing Unicode titles.
    let ordered = songs
        .first()
        .is_some_and(|song| song.borrow().realm_order.is_some())
        && matches!(options.sort, Sort::Title | Sort::Collection);
    let mut matched = Vec::new();
    let mut keyed = Vec::new();
    for (index, song) in songs.iter().enumerate() {
        let song = song.borrow();
        if options
            .favorites
            .as_ref()
            .is_some_and(|favorites| !favorites.contains(&song.id))
            || (!collection.is_empty()
                && !song.collections.iter().any(|name| norm(name) == collection))
        {
            continue;
        }
        if !tags.is_empty() {
            let matching = song
                .tags
                .iter()
                .map(|tag| norm(tag))
                .filter(|tag| tags.contains(tag));
            let matches = if options.tag_all {
                matching.collect::<HashSet<_>>().len() == tags.len()
            } else {
                matching.into_iter().next().is_some()
            };
            if !matches {
                continue;
            }
        }
        if search.matches(song) {
            if ordered {
                matched.push(index);
                continue;
            }
            let title = sort_text(&song.title);
            let primary = match options.sort {
                Sort::Title if song.title_unicode.as_deref().is_none_or(str::is_empty) => None,
                sort => Some(sort_value(song, sort)),
            };
            keyed.push((index, primary, title));
        }
    }
    if ordered {
        if options.sort == Sort::Collection {
            matched.sort_by_key(|&i| {
                songs[i]
                    .borrow()
                    .realm_order
                    .as_ref()
                    .map_or(usize::MAX, |v| v.collection)
            });
        }
        if options.descending {
            matched.reverse();
        }
        return matched;
    }
    keyed.sort_unstable_by(
        |(a_index, a_primary, a_title), (b_index, b_primary, b_title)| {
            let order = match (a_primary, b_primary) {
                (Some(a), Some(b)) => a.compare(b),
                (Some(SortValue::Text(a)), None) => natural_cmp(a, b_title),
                (None, Some(SortValue::Text(b))) => natural_cmp(a_title, b),
                _ => Ordering::Equal,
            };
            order
                .then_with(|| natural_cmp(a_title, b_title))
                .then_with(|| a_index.cmp(b_index))
        },
    );
    if options.descending {
        keyed.reverse();
    }
    keyed.into_iter().map(|(index, _, _)| index).collect()
}

#[cfg(test)]
mod tests;
