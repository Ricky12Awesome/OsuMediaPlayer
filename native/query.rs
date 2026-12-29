use crate::{
    model::{Map, Song},
    prefs::Sort,
};
use std::{
    borrow::{Borrow, Cow},
    cmp::Reverse,
    collections::{HashMap, HashSet},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

mod search;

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

pub(crate) fn norm(value: &str) -> Cow<'_, str> {
    if !value.is_ascii() {
        value.nfkc().collect::<String>().to_lowercase().into()
    } else if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        value.to_ascii_lowercase().into()
    } else {
        value.into()
    }
}

// Comparing these keys as plain strings ignores case and accents, and orders numbers by value.
pub(crate) fn sort_key(value: &str) -> Cow<'_, str> {
    let mut key = norm(value);
    if !key.is_ascii() {
        key = key
            .nfd()
            .filter(|&ch| !is_combining_mark(ch))
            .collect::<String>()
            .into();
    }
    if key.bytes().any(|byte| byte.is_ascii_digit()) {
        key = rank_numbers(&key).into();
    }
    key
}

// Of two numbers the longer is larger, so put the length in front. The length is made of
// digits as well (8 is "8", 9 is "90", 10 is "91"), which keeps numbers in their place among
// other characters.
fn rank_numbers(text: &str) -> String {
    let mut ranked = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(start) = rest.find(|ch: char| ch.is_ascii_digit()) {
        ranked.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(rest.len());
        let number = rest[..end].trim_start_matches('0');
        ranked.extend(std::iter::repeat_n('9', number.len() / 9));
        ranked.extend(char::from_digit((number.len() % 9) as u32, 10));
        ranked.push_str(number);
        rest = &rest[end..];
    }
    ranked.push_str(rest);
    ranked
}

pub fn tag_facets(songs: &[impl Borrow<Song>]) -> Vec<(String, usize)> {
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for tag in songs.iter().flat_map(|song| &song.borrow().tags) {
        // Tags with equal keys, such as 1 and 01, stay in the order they appeared.
        let seen = counts.len();
        counts.entry(tag).or_insert((0, seen)).0 += 1;
    }
    let mut tags: Vec<_> = counts.into_iter().collect();
    tags.sort_by_cached_key(|&(tag, (count, seen))| (Reverse(count), sort_key(tag), seen));
    tags.into_iter()
        .map(|(tag, (count, _))| (tag.to_owned(), count))
        .collect()
}

pub fn collection_facets(songs: &[impl Borrow<Song>], names: Vec<String>) -> Vec<(String, usize)> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for name in songs.iter().flat_map(|song| &song.borrow().collections) {
        *counts.entry(name).or_default() += 1;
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
    let matches = filter(options);
    let mut order: Vec<_> = (0..songs.len())
        .filter(|&index| matches(songs[index].borrow()))
        .collect();
    sort(songs, &mut order, options.sort);
    if options.descending {
        order.reverse();
    }
    order
}

/// The positions of the maps that a search finds in a song, or of all if it finds none.
pub fn maps(song: &Song, search: &str) -> Vec<usize> {
    let found: Vec<_> = parse(search).maps(song).collect();
    if found.is_empty() {
        (0..song.maps.len()).collect()
    } else {
        found
    }
}

fn parse(search: &str) -> search::Search {
    // Bound the search to 1,000 UTF-16 code units, without half of a pair at the end.
    let text: String = char::decode_utf16(search.encode_utf16().take(1000))
        .map_while(Result::ok)
        .collect();
    search::Search::parse(&text, chrono::Utc::now())
}

fn filter(options: &Query) -> impl Fn(&Song) -> bool {
    let search = parse(&options.search);
    let collection = norm(&options.collection);
    let tags: Vec<_> = options
        .tags
        .iter()
        .map(|tag| norm(tag))
        .filter(|tag| !tag.is_empty())
        .collect();
    let has = |names: &[String], wanted: &str| names.iter().any(|name| norm(name) == wanted);
    move |song| {
        let has_tag = |tag: &Cow<'_, str>| has(&song.tags, tag);
        options
            .favorites
            .as_ref()
            .is_none_or(|favorites| favorites.contains(&song.id))
            && (collection.is_empty() || has(&song.collections, &collection))
            && (tags.is_empty()
                || if options.tag_all {
                    tags.iter().all(has_tag)
                } else {
                    tags.iter().any(has_tag)
                })
            && search.matches(song)
    }
}

// Songs arrive in Realm's title order and the matches are still in it, so sorting by title
// has nothing to do, and every sort here is stable to fall back on it.
fn sort(songs: &[impl Borrow<Song>], order: &mut [usize], sort: Sort) {
    match sort {
        Sort::Artist => sort_by(songs, order, |song| sort_key(&song.artist)),
        Sort::Tags => sort_by(songs, order, |song| sort_key(&song.realm_order.tags)),
        Sort::Added => sort_by(songs, order, |song| song.realm_order.added),
        Sort::DateAdded => sort_by(songs, order, |song| song.date_added_at),
        Sort::DateSubmitted => sort_by(songs, order, |song| song.date_submitted_at),
        Sort::DateRanked => sort_by(songs, order, |song| song.date_ranked_at),
        Sort::LastPlayed => sort_by(songs, order, |song| song.last_played_at),
        Sort::Stars => sort_by(songs, order, |song| rank(song.realm_order.stars)),
        Sort::Duration => sort_by(songs, order, |song| lowest(song, |map| map.duration)),
        Sort::Bpm => sort_by(songs, order, |song| lowest(song, |map| map.bpm)),
        Sort::Collection => {
            order.sort_by_key(|&index| songs[index].borrow().realm_order.collection)
        }
        Sort::Title => {}
    }
}

fn sort_by<'a, S: Borrow<Song>, K: Ord>(
    songs: &'a [S],
    order: &mut [usize],
    key: impl Fn(&'a Song) -> K,
) {
    order.sort_by_cached_key(|&index| {
        let song = songs[index].borrow();
        (key(song), sort_key(&song.title))
    });
}

// The reader never stores a negative number, and the bits of others sort like their values.
fn rank(number: f64) -> u64 {
    number.to_bits()
}

fn lowest(song: &Song, value: fn(&Map) -> f64) -> Option<u64> {
    song.maps.iter().map(|map| rank(value(map))).min()
}

#[cfg(test)]
mod tests;
