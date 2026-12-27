use super::*;
use crate::new_regions::tests::{Fixture, insertion, region};
use dalsegno_store::changes::NewRegion;

/// Exports clips of the first change, whose new region is at 2,200 to 2,700 s. Version 1 has a
/// period of 3,000 s. Version 2 is on air from 10,000 s with 3,500 s, and holds it at 11,700 s.
fn with_clips(clips: &[(f64, f64)]) -> Exported {
    let fixture = Fixture::new(insertion);
    export(&fixture, fixture.changes[0], clips);
    read(&fixture, fixture.changes[0])
}

fn export(fixture: &Fixture, change: i64, clips: &[(f64, f64)]) {
    for (index, (start, end)) in clips.iter().enumerate() {
        fixture
            .database
            .connection()
            .execute(
                "INSERT INTO clips (state, name, kind, change_id, stream_id, start_time, end_time,
                 video_itag, audio_itag, sq_first, sq_last, duration, metadata)
                 VALUES ('exported', ?1, 'addition', ?2, ?3, ?4, ?5, 248, 140, 1, 2, 1, '{}')",
                (format!("clip {index}"), change, fixture.stream, start, end),
            )
            .unwrap();
    }
}

fn read(fixture: &Fixture, change: i64) -> Exported {
    let status = fixture.database.change_status(change).unwrap().unwrap();
    exported(&fixture.database, &status).unwrap()
}

/// The second change, which replaced 500 s of version 1 at 3,000 s with other audio.
fn replacement() -> Fixture {
    Fixture::new(|first| {
        let mut regions: Vec<NewRegion> = insertion(first);
        regions.push(region("deleted", 3_000.0, 3_500.0, None));
        regions
    })
}

#[test]
fn a_change_with_no_clip_is_not_exported() {
    let found = with_clips(&[]);

    assert!(!found.is_done);
    assert!(found.is_deadline_free, "it lost nothing");
}

#[test]
fn the_first_airing_or_one_a_few_cycles_later_counts() {
    assert!(with_clips(&[(2_198.0, 2_702.0)]).is_done);
    assert!(with_clips(&[(5_203.0, 5_699.0)]).is_done);
}

#[test]
fn an_airing_in_a_later_version_counts_where_that_version_plays_it() {
    assert!(with_clips(&[(18_700.0, 19_200.0)]).is_done);
    assert!(!with_clips(&[(17_200.0, 17_700.0)]).is_done);
}

#[test]
fn several_clips_count_together() {
    assert!(!with_clips(&[(2_200.0, 2_450.0)]).is_done);
    assert!(!with_clips(&[(2_200.0, 2_450.0), (5_200.0, 5_450.0)]).is_done);
    assert!(with_clips(&[(2_200.0, 2_450.0), (5_450.0, 5_700.0)]).is_done);
}

#[test]
fn a_whole_cycle_holds_every_part() {
    assert!(with_clips(&[(4_000.0, 7_000.0)]).is_done);
}

#[test]
fn a_deleted_part_binds_the_deadline_until_it_is_exported() {
    let fixture = replacement();
    let change = fixture.changes[1];
    let before = read(&fixture, change);
    // The same time of the old version's cycle, two cycles later.
    export(&fixture, change, &[(9_000.0, 9_500.0)]);

    let after = read(&fixture, change);

    assert!(!before.is_deadline_free);
    assert!(after.is_deadline_free);
    assert!(!after.is_done, "the new part is still to be exported");
}

#[test]
fn a_change_that_only_lost_a_part_is_done_once_that_is_exported() {
    let fixture = Fixture::new(|first| {
        vec![
            region("existing", 10_000.0, 13_500.0, Some((first, 1_000.0))),
            region("deleted", 3_000.0, 3_500.0, None),
        ]
    });
    let change = fixture.changes[1];
    let before = read(&fixture, change).is_done;
    export(&fixture, change, &[(3_000.0, 3_500.0)]);

    assert_eq!((before, read(&fixture, change).is_done), (false, true));
}
