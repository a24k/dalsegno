use super::*;
use dalsegno_store::changes::{Confirmation, NewChange, NewRegion, NewVersion};
use dalsegno_store::fragments::{FragmentRow, HeadSample};
use dalsegno_store::programs::NewProgram;
use dalsegno_store::streams::NewStream;

const AUDIO: u32 = 140;
const VIDEO: u32 = 248;
const FRAGMENT_SECONDS: f64 = 5.0;
const HEAD_TIME: f64 = 20_000.0;
const OBSERVED_AT_MS: i64 = 1_800_000_000_000;
const HOUR_MS: i64 = 3_600_000;

/// Version 1 held from 1,000 s with a 3,000 s period, version 2 held from 10,000 s with a
/// 3,500 s period. Change 1 made version 1 with a new region at 2,200–2,700 s; change 2 made
/// version 2 with the regions `later` gives.
pub(crate) struct Fixture {
    pub(crate) database: Database,
    pub(crate) stream: i64,
    pub(crate) changes: [i64; 2],
    versions: [i64; 2],
}

pub(crate) fn region(class: &str, start: f64, end: f64, matched: Option<(i64, f64)>) -> NewRegion {
    NewRegion {
        class: class.to_string(),
        start,
        end,
        match_version: matched.map(|(version, _)| version),
        match_start: matched.map(|(_, at)| at),
    }
}

fn fragment(stream_id: i64, itag: u32, sq: u64) -> FragmentRow {
    FragmentRow {
        stream_id,
        itag,
        sq,
        stream_time: (sq - 1) as f64 * FRAGMENT_SECONDS,
        duration: FRAGMENT_SECONDS,
        size: 1,
        fetched_at: 0,
    }
}

fn stream(database: &Database) -> i64 {
    database
        .insert_stream(&NewStream {
            video_id: "abcDEF123_-".to_string(),
            title: "Example TV".to_string(),
            channel_id: None,
            channel_name: None,
            thumbnail_url: None,
            video_itag: Some(VIDEO),
            audio_itag: AUDIO,
            fragment_len: FRAGMENT_SECONDS,
            registered_at: 0,
        })
        .unwrap()
}

fn program(database: &Database) -> i64 {
    database
        .insert_program(&NewProgram {
            short_name: "Example TV".to_string(),
            channel_id: None,
            name_template: "{name}".to_string(),
            addition_suffix: "x".to_string(),
            artist: None,
            content_date: None,
            description: None,
            audio_language: None,
            output_dir: "Example TV".to_string(),
        })
        .unwrap()
}

impl Fixture {
    pub(crate) fn new(later: impl Fn(i64) -> Vec<NewRegion>) -> Self {
        let database = Database::open_in_memory().unwrap();
        let stream = stream(&database);
        let program = program(&database);
        let version = |period: f64, anchor_time: f64| {
            database
                .insert_version(&NewVersion {
                    program_id: program,
                    stream_id: stream,
                    period,
                    anchor_time,
                    seen_at: 0,
                    on_air_from: anchor_time,
                })
                .unwrap()
        };
        let old = version(2_500.0, 0.0);
        let first = version(3_000.0, 1_000.0);
        let second = version(3_500.0, 10_000.0);
        let confirm = |old_version_id: i64, new_version_id: i64, regions: Vec<NewRegion>| {
            let id = database
                .insert_change(&NewChange {
                    program_id: program,
                    stream_id: stream,
                    detected_at: 0,
                    old_version_id,
                    start_time: 0.0,
                    delta: 0.0,
                    dvr_deadline_at: 0,
                })
                .unwrap();
            database
                .confirm_change(&Confirmation {
                    change_id: id,
                    new_version_id,
                    checks: "[]".to_string(),
                    boundaries: "[]".to_string(),
                    regions,
                })
                .unwrap();
            id
        };
        let first_change = confirm(
            old,
            first,
            vec![
                region("existing", 1_000.0, 2_200.0, Some((old, 0.0))),
                region("new", 2_200.0, 2_700.0, None),
            ],
        );
        let second_change = confirm(first, second, later(first));
        for sq in 1..=4_000 {
            database.put_fragment(&fragment(stream, AUDIO, sq)).unwrap();
        }
        Self {
            database,
            stream,
            changes: [first_change, second_change],
            versions: [first, second],
        }
    }

    fn followed(self) -> Self {
        self.database
            .put_head_sample(&HeadSample {
                stream_id: self.stream,
                observed_at: OBSERVED_AT_MS,
                head_sq: 4_000,
                head_time: HEAD_TIME,
            })
            .unwrap();
        self
    }

    fn places(&self, now_ms: i64) -> Vec<NewRegionPlace> {
        new_region_places(&self.database, self.changes[0], now_ms).unwrap()
    }
}

/// 500 s added 1,000 s into version 1's cycle, before the new region.
pub(crate) fn insertion(first: i64) -> Vec<NewRegion> {
    vec![
        region("existing", 10_000.0, 11_000.0, Some((first, 1_000.0))),
        region("new", 11_000.0, 11_500.0, None),
        region("existing", 11_500.0, 13_500.0, Some((first, 2_000.0))),
    ]
}

/// 500 s added 2,500 s into version 1's cycle, inside the new region.
fn cut_into(first: i64) -> Vec<NewRegion> {
    vec![
        region("existing", 10_000.0, 11_500.0, Some((first, 1_000.0))),
        region("new", 11_500.0, 12_000.0, None),
        region("existing", 12_000.0, 13_500.0, Some((first, 2_500.0))),
    ]
}

#[test]
fn a_new_region_is_placed_in_the_latest_cycle_through_later_changes() {
    let fixture = Fixture::new(insertion).followed();

    let places = fixture.places(OBSERVED_AT_MS);

    assert_eq!(places.len(), 1);
    assert_eq!(
        places[0].latest,
        Latest::Placed {
            start: 18_700.0,
            end: 19_200.0,
            version: fixture.versions[1],
            changed_inside: false,
        }
    );
}

#[test]
fn a_new_region_of_the_version_on_air_is_placed_in_its_latest_cycle() {
    let fixture = Fixture::new(insertion).followed();

    let places = new_region_places(&fixture.database, fixture.changes[1], OBSERVED_AT_MS).unwrap();

    assert_eq!(
        places[0].latest,
        Latest::Placed {
            start: 18_000.0,
            end: 18_500.0,
            version: fixture.versions[1],
            changed_inside: false,
        }
    );
}

#[test]
fn a_region_a_later_change_cut_into_is_placed_and_says_so() {
    let fixture = Fixture::new(cut_into).followed();

    let places = fixture.places(OBSERVED_AT_MS);

    assert_eq!(
        places[0].latest,
        Latest::Placed {
            start: 18_200.0,
            end: 19_200.0,
            version: fixture.versions[1],
            changed_inside: true,
        }
    );
}

/// Everything after the first 1,000 s of version 1 replaced.
fn replaced(first: i64) -> Vec<NewRegion> {
    vec![
        region("existing", 10_000.0, 11_000.0, Some((first, 1_000.0))),
        region("new", 11_000.0, 13_500.0, None),
        region("deleted", 2_000.0, 4_000.0, None),
    ]
}

#[test]
fn a_region_whose_edges_a_later_change_removed_is_not_placed() {
    let fixture = Fixture::new(replaced).followed();

    let places = fixture.places(OBSERVED_AT_MS);

    assert_eq!(
        places[0].latest,
        Latest::Unplaced {
            reason: Unplaced::Reshaped
        }
    );
}

#[test]
fn a_stream_never_followed_gives_no_place_and_no_dvr_answer() {
    let fixture = Fixture::new(insertion);

    let places = fixture.places(OBSERVED_AT_MS);

    assert_eq!(
        places[0].latest,
        Latest::Unplaced {
            reason: Unplaced::NotFollowed
        }
    );
    assert_eq!(places[0].first_airing_in_dvr, None);
}

#[test]
fn the_first_airing_leaves_the_dvr_five_days_after_it_aired() {
    let fixture = Fixture::new(insertion).followed();
    // The region began 17,800 s before the head was seen.
    let aired = OBSERVED_AT_MS - 17_800_000;

    assert_eq!(
        fixture.places(aired + 119 * HOUR_MS)[0].first_airing_in_dvr,
        Some(true)
    );
    assert_eq!(
        fixture.places(aired + 121 * HOUR_MS)[0].first_airing_in_dvr,
        Some(false)
    );
}

#[test]
fn video_is_stored_whole_in_part_or_not_at_all() {
    let fixture = Fixture::new(insertion).followed();
    // 2,200 s and 2,700 s fall in fragments 441 and 541.
    let store = |range: std::ops::RangeInclusive<u64>| {
        for sq in range {
            fixture
                .database
                .put_fragment(&fragment(fixture.stream, VIDEO, sq))
                .unwrap();
        }
    };

    assert_eq!(
        fixture.places(OBSERVED_AT_MS)[0].video,
        VideoStored::Missing
    );
    store(441..=500);
    assert_eq!(
        fixture.places(OBSERVED_AT_MS)[0].video,
        VideoStored::Partial
    );
    store(501..=541);
    assert_eq!(fixture.places(OBSERVED_AT_MS)[0].video, VideoStored::Stored);
}

#[test]
fn an_unknown_change_is_not_found() {
    let fixture = Fixture::new(insertion);

    let found = new_region_places(&fixture.database, 999, OBSERVED_AT_MS);

    assert!(matches!(found, Err(AcquireError::NotFound("change"))));
}

#[test]
fn a_returning_region_is_placed_as_a_new_one_is() {
    let fixture = Fixture::new(|first| {
        let mut regions = insertion(first);
        regions[1].class = "revival".to_string();
        regions
    })
    .followed();

    let places = new_region_places(&fixture.database, fixture.changes[1], OBSERVED_AT_MS).unwrap();

    assert!(matches!(places[0].latest, Latest::Placed { .. }));
}
