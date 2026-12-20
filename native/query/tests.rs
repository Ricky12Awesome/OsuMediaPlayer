use super::{Query, facets, query, search::Search};
use crate::model::{BeatmapSearchData, Song};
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
fn difficulty_filters_share_one_beatmap_and_support_legacy_songs() {
    let song = Song {
        bpm: 180.0,
        duration: 150.0,
        tags: vec!["mapper".into()],
        beatmap_search: vec![
            BeatmapSearchData {
                bpm: 180.0,
                duration: 150.0,
                status: 1,
                user_tags: vec!["Meta/Ｃustom Skin".into()],
                ..BeatmapSearchData::default()
            },
            BeatmapSearchData {
                bpm: 200.0,
                duration: 315.0,
                last_played_at: 1,
                status: 4,
                ..BeatmapSearchData::default()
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
    ] {
        assert!(!Search::parse(input, now).matches(&song), "{input}");
    }
    let legacy = Song {
        beatmap_search: Vec::new(),
        ..song
    };
    assert!(Search::parse("status=unknown bpm=180 played=no", now).matches(&legacy));
}

fn time(value: &str) -> DateTime<Utc> {
    value.parse().unwrap()
}

#[test]
fn date_ranges_and_elapsed_calendar_units() {
    let now = time("2024-03-31T12:00:00Z");
    let song = Song {
        date_submitted_at: time("2024-02-29T12:00:00Z").timestamp_millis(),
        last_played_at: time("2024-02-29T12:00:00Z").timestamp_millis(),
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
    assert!(Search::parse("lastplayed>1y", now).matches(&Song::default()));
}

#[test]
fn ordering_and_facets_follow_detached_index_rules() {
    let songs = [
        Song {
            id: "a".into(),
            title: "Track 10".into(),
            date_added_at: 2,
            added_at: 1,
            collections: vec!["List 10".into()],
            tags: vec!["rare".into(), "common".into()],
            ..Song::default()
        },
        Song {
            id: "b".into(),
            title: "Track 2".into(),
            title_unicode: Some("Tráck 02".into()),
            date_added_at: 1,
            added_at: 2,
            collections: vec!["List 2".into()],
            tags: vec!["common".into()],
            ..Song::default()
        },
        Song {
            id: "c".into(),
            title: "Alpha".into(),
            title_unicode: Some("Track 2".into()),
            date_added_at: 3,
            added_at: 3,
            collections: vec!["List 10".into()],
            tags: vec!["common".into()],
            ..Song::default()
        },
    ];
    let mut options = Query::default();
    assert_eq!(query(&songs, &options), [2, 1, 0]);
    options.descending = true;
    assert_eq!(query(&songs, &options), [0, 1, 2]);
    options.descending = false;
    options.sort = "dateAdded".into();
    assert_eq!(query(&songs, &options), [1, 0, 2]);
    options.sort = "added".into();
    assert_eq!(query(&songs, &options), [0, 1, 2]);
    assert_eq!(
        facets(&songs, true),
        [("List 2".into(), 1), ("List 10".into(), 2)]
    );
    assert_eq!(
        facets(&songs, false),
        [("common".into(), 3), ("rare".into(), 1)]
    );

    options.collection = "ＬＩＳＴ １０".into();
    options.tags = vec!["ＣＯＭＭＯＮ".into(), "RARE".into(), "rare".into()];
    assert_eq!(query(&songs, &options), [0, 2]);
    options.tag_all = true;
    assert_eq!(query(&songs, &options), [0]);
    options.favorites = Some(["c".into()].into());
    assert!(query(&songs, &options).is_empty());
}

#[test]
fn realm_order_keeps_grouped_titles_and_empty_collections() {
    use crate::model::RealmOrder;
    let songs =
        [("Z", 1, "B"), ("A", usize::MAX, ""), ("C", 0, "C")].map(|(title, collection, name)| {
            Song {
                title: title.into(),
                collections: if name.is_empty() {
                    vec![]
                } else {
                    vec![name.to_owned()]
                },
                realm_order: Some(RealmOrder {
                    collection,
                    stars: 0.,
                    added: 0,
                    tags: String::new(),
                }),
                ..Default::default()
            }
        });
    let mut q = Query {
        sort: "title".into(),
        ..Default::default()
    };
    assert_eq!(query(&songs, &q), [0, 1, 2]);
    q.sort = "collection".into();
    assert_eq!(query(&songs, &q), [2, 0, 1]);
    q.descending = true;
    assert_eq!(query(&songs, &q), [1, 0, 2]);
    assert_eq!(
        super::collection_facets(&songs, vec!["C".into(), "B".into(), "Empty".into()]),
        [("C".into(), 1), ("B".into(), 1), ("Empty".into(), 0)]
    );
}
