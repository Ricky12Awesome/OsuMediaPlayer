use super::{Query, collection_facets, maps, query, search::Search, sort_key, tag_facets};
use crate::{
    model::{Map, RealmOrder, Song},
    prefs::Sort,
};
use chrono::{DateTime, Utc};

#[test]
fn terms_and_text_operators_use_normalized_metadata() {
    let song = Song {
        title: "Night 2".into(),
        title_unicode: Some("ＮＩＧＨＴ Ω".into()),
        artist: "First Artist".into(),
        artist_unicode: Some("別名".into()),
        source: "Game Series".into(),
        tags: vec!["J-Pop".into(), "status=invalid".into()],
        collections: vec!["Playlist".into()],
        maps: vec![Map::default()],
        ..Song::default()
    };
    let now = Utc::now();
    for input in [
        r#"night "first artist" j-pop playlist"#,
        r#"artist="別名" title:ω source="game series""#,
        "status=invalid",
        "artist!=missing",
    ] {
        assert!(Search::parse(input, now).matches(&song), "{input}");
    }
    for input in ["night missing", "title!=ω", "artist!=first", "source>game"] {
        assert!(!Search::parse(input, now).matches(&song), "{input}");
    }
}

#[test]
fn difficulty_filters_share_one_beatmap() {
    let song = Song {
        bpm: 180.0,
        duration: 150.0,
        tags: vec!["mapper".into()],
        maps: vec![
            Map {
                bpm: 180.0,
                duration: 150.0,
                status: 1,
                user_tags: vec!["Meta/Ｃustom Skin".into()],
                ..Map::default()
            },
            Map {
                bpm: 200.0,
                duration: 315.0,
                last_played_at: 1,
                status: 4,
                ..Map::default()
            },
        ],
        ..Song::default()
    };
    let now = Utc::now();
    for input in [
        "length>=120 length<=300 bpm=0xb4 status=r,l unplayed=",
        r#"tag="meta/custom skin" played=0"#,
        "status!=r played=yes length!=150",
        "status>=r played>yes",
    ] {
        assert!(Search::parse(input, now).matches(&song), "{input}");
    }
    for input in [
        "length>=300 bpm=180",
        "tag=mapper",
        "status=r played=yes",
        "status>=r,l",
        r#"bpm>" ""#,
    ] {
        assert!(!Search::parse(input, now).matches(&song), "{input}");
    }
}

#[test]
fn searches_find_maps_by_name_within_a_song() {
    let map = |name: &str, stars| Map {
        name: name.into(),
        stars,
        ..Map::default()
    };
    let song = Song {
        title: "Night Drive".into(),
        maps: vec![
            map("Hard", 3.2),
            map("Ｍapper's Insane", 4.996),
            map("Insane", 5.0),
        ],
        ..Song::default()
    };
    let now = Utc::now();
    for (input, expected) in [
        ("night", &[0, 1, 2][..]),
        ("INSANE", &[1, 2]),
        ("night insane mapper", &[1]),
        (r#""mapper's insane""#, &[1]),
        ("diff=insane", &[1, 2]),
        ("difficulty!=insane", &[0]),
        // What the list shows as 5.00 counts as 5.
        ("stars=5", &[1, 2]),
        ("sr<5 star>3", &[0]),
    ] {
        assert!(Search::parse(input, now).matches(&song), "{input}");
        assert_eq!(maps(&song, input), expected, "{input}");
    }
    // One map has to match all of it. A song that is shown anyway lists every map.
    for input in ["hard insane", "hard stars>4", "diff=night", "stars>easy"] {
        assert!(!Search::parse(input, now).matches(&song), "{input}");
        assert_eq!(maps(&song, input), [0, 1, 2], "{input}");
    }
}

fn time(value: &str) -> DateTime<Utc> {
    value.parse().unwrap()
}

#[test]
fn date_ranges_and_elapsed_calendar_units() {
    let now = time("2024-03-31T12:00:00Z");
    let song = Song {
        date_submitted_at: time("2024-02-29T12:00:00Z").timestamp_millis(),
        maps: vec![Map {
            last_played_at: time("2024-02-29T12:00:00Z").timestamp_millis(),
            ..Map::default()
        }],
        ..Song::default()
    };
    for input in [
        "created=2024 submitted=2024-02 submitted=2024-02-29",
        "submitted<=2024-02 submitted>=2024-02 submitted<2024-03",
        "lastplayed=1M lastplayed>1m lastplayed<1M1s",
    ] {
        assert!(Search::parse(input, now).matches(&song), "{input}");
    }
    for input in [
        "submitted>2024-02",
        "submitted!=2024",
        "ranked!=2024",
        "created=2023-02-29",
    ] {
        assert!(!Search::parse(input, now).matches(&song), "{input}");
    }
    let never_played = Song {
        maps: vec![Map::default()],
        ..Song::default()
    };
    assert!(Search::parse("lastplayed>1y", now).matches(&never_played));
}

#[test]
fn sort_keys_ignore_case_and_accents_and_compare_numbers_by_value() {
    let sorted = [
        "",
        "-1",
        "0",
        "1",
        "9",
        "10",
        "99999999",
        "123456789",
        "1234567890",
        "9".repeat(18).as_str(),
        "9".repeat(19).as_str(),
        ":",
        "Track",
        "track -",
        "Tráck 02",
        "track 2b",
        "TRACK 10",
        "track a",
    ]
    .map(|name| sort_key(name).into_owned());
    assert!(sorted.is_sorted_by(|a, b| a < b), "{sorted:?}");
    for (a, b) in [
        ("Ｔｒáｃｋ 02", "track 2"),
        ("000", "0"),
        ("a1b01", "A01b1"),
    ] {
        assert_eq!(sort_key(a), sort_key(b));
    }
}

#[test]
fn filters_sorts_and_facets_use_the_stored_values() {
    let song = |id: &str, title: &str, added, tags: &[&str], collection: &str| Song {
        id: id.into(),
        title: title.into(),
        date_added_at: added,
        tags: tags.iter().map(|&tag| tag.into()).collect(),
        collections: vec![collection.into()],
        maps: vec![
            Map {
                duration: added as f64,
                ..Map::default()
            },
            Map {
                duration: 500.0,
                ..Map::default()
            },
        ],
        ..Song::default()
    };
    let songs = [
        song("a", "Track 10", 1, &["rare", "common"], "List 10"),
        song("b", "Track 2", 1, &["common"], "List 2"),
        song("c", "Alpha", 3, &["common"], "List 10"),
    ];
    let mut options = Query {
        sort: Sort::DateAdded,
        ..Query::default()
    };
    assert_eq!(query(&songs, &options), [1, 0, 2]);
    options.sort = Sort::Duration;
    assert_eq!(query(&songs, &options), [1, 0, 2]);
    options.descending = true;
    assert_eq!(query(&songs, &options), [2, 0, 1]);
    assert_eq!(
        tag_facets(&songs),
        [("common".into(), 3), ("rare".into(), 1)]
    );

    options.descending = false;
    options.collection = "ＬＩＳＴ １０".into();
    options.tags = vec!["ＣＯＭＭＯＮ".into(), "RARE".into(), "rare".into()];
    assert_eq!(query(&songs, &options), [0, 2]);
    options.tag_all = true;
    assert_eq!(query(&songs, &options), [0]);
    options.favorites = Some(["c".into()].into());
    assert!(query(&songs, &options).is_empty());
}

#[test]
fn title_and_collection_sorts_follow_realm() {
    let songs = [("Z", 1), ("A", usize::MAX), ("C", 0)].map(|(title, collection)| Song {
        title: title.into(),
        realm_order: RealmOrder {
            collection,
            ..RealmOrder::default()
        },
        ..Song::default()
    });
    let mut options = Query {
        sort: Sort::Title,
        ..Query::default()
    };
    assert_eq!(query(&songs, &options), [0, 1, 2]);
    options.sort = Sort::Collection;
    assert_eq!(query(&songs, &options), [2, 0, 1]);
    options.descending = true;
    assert_eq!(query(&songs, &options), [1, 0, 2]);
}

#[test]
fn collections_keep_their_order_and_include_empty_ones() {
    let songs = ["B", "C", "B"].map(|name| Song {
        collections: vec![name.into()],
        ..Song::default()
    });
    assert_eq!(
        collection_facets(&songs, ["C", "B", "Empty"].map(String::from).into()),
        [("C".into(), 1), ("B".into(), 2), ("Empty".into(), 0)]
    );
}

#[test]
fn searches_see_changes_to_a_song_they_already_searched() {
    let mut song = std::sync::Arc::new(Song {
        title: "First".into(),
        maps: vec![Map::default()],
        ..Song::default()
    });
    let options = Query {
        search: "added".into(),
        ..Query::default()
    };
    assert!(query(&[song.clone()], &options).is_empty());
    Song::edit(&mut song).tags.push("added".into());
    assert_eq!(query(&[song], &options), [0]);
}
