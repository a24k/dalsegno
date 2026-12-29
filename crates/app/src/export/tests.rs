//! An export and a publish through real ffmpeg. Everything is generated, so no fixtures are needed,
//! and the tests return early where ffmpeg is not installed. Nothing here can reach the origin,
//! as fragments are stored up front and the step that fetches them is left out.

use super::candidates::{Using, candidates_with};
use super::draft::export_with;
use super::*;
use chrono_tz::Tz;
use dalsegno_core::container::read_timing;
use dalsegno_core::export::{Evidence, Interval, parse_black, refine_period};
use dalsegno_store::clips::PlexStatus;
use dalsegno_store::fragments::{FragmentRow, HeadSample};
use dalsegno_store::streams::NewStream;
use dalsegno_test_support::require_fixtures;
use rusqlite::params;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tempfile::{TempDir, tempdir};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STREAM: &str = "AAAAAAAAAAA";
const START_SQ: u64 = 100;
const STREAM_TIME: f64 = 1_000.0;
const SECONDS: f64 = 8.0;
const ZONE: Tz = Tz::Asia__Tokyo;
const NAMED_AT: i64 = 1_793_372_160;
const NAME: &str = "Example TV 20261030-2356 追加分 (2026)";
const VIDEO_ITAG: u32 = 248;
const AUDIO_ITAG: u32 = 140;
const PLENTY: u64 = 100 * 1024 * 1024 * 1024;
const WATCH_INTERVAL: Duration = Duration::from_millis(10);

struct Setup {
    root: TempDir,
    library: Library,
    tools: Ffmpeg,
}

/// Exports a clip from what is stored, asking the origin for nothing.
async fn export_stored(
    setup: &Setup,
    clip: i64,
    request: &ExportRequest,
    destination: Option<&Destination>,
) -> Result<ExportReport, AcquireError> {
    let ensure = Using(async |_: &StreamRow, _, _, _| Ok(()));
    let progress = |_: f64| {};
    export_with(
        &setup.library,
        &setup.tools,
        &ExportTarget {
            clip,
            request: request.clone(),
        },
        destination,
        ZONE,
        &ensure,
        &progress,
    )
    .await
}

/// Builds a clip in the work area, then returns what was built.
async fn build(setup: &Setup, clip: i64) -> CutReport {
    let report = export_stored(setup, clip, &built(), None).await.unwrap();
    report.built.unwrap()
}

/// Asks for a build that stops in the work area, with its poster a second in.
fn built() -> ExportRequest {
    ExportRequest {
        poster_seconds: Some(1.0),
        publish: false,
        ..ExportRequest::default()
    }
}

/// Records a draft, and a head sample that dates `time` at `NAMED_AT`.
fn draft_at(setup: &Setup, kind: &str, start: f64, end: f64, version: Option<i64>) -> i64 {
    let database = lock(&setup.library.database).unwrap();
    database
        .put_head_sample(&HeadSample {
            stream_id: 1,
            observed_at: NAMED_AT * 1000,
            head_sq: START_SQ,
            head_time: start,
        })
        .unwrap();
    database
        .connection()
        .execute(
            "INSERT INTO clips (state, kind, stream_id, version_id, start_time, end_time)
             VALUES ('draft', ?1, 1, ?2, ?3, ?4)",
            params![kind, version, start, end],
        )
        .unwrap();
    database.connection().last_insert_rowid()
}

/// A draft of an addition of six seconds over the stored fragment.
fn draft(setup: &Setup) -> i64 {
    draft_at(setup, "addition", STREAM_TIME, STREAM_TIME + 6.0, None)
}

fn destination(setup: &Setup, plex: Option<&MockServer>) -> Destination {
    let library_root = setup.root.path().join("library");
    fs::create_dir_all(&library_root).unwrap();
    Destination {
        library_root,
        ownership: Ownership {
            mode: 0o640,
            owner: None,
        },
        plex: plex.map(|server| PlexTarget {
            url: server.uri(),
            token: Redacted::new("token".to_string()),
            section: 3,
        }),
    }
}

fn generate(ffmpeg: &Path, args: &[&str], output: &Path) -> Vec<u8> {
    let status = Command::new(ffmpeg)
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(output)
        .status()
        .unwrap();
    assert!(status.success());
    fs::read(output).unwrap()
}

fn store_fragment(library: &Library, id: i64, itag: u32, bytes: &[u8]) {
    library.store.write(id, itag, START_SQ, bytes).unwrap();
    lock(&library.database)
        .unwrap()
        .put_fragment(&FragmentRow {
            stream_id: id,
            itag,
            sq: START_SQ,
            stream_time: STREAM_TIME,
            duration: SECONDS,
            size: bytes.len() as u64,
            fetched_at: 0,
        })
        .unwrap();
}

/// Registers a stream with one long fragment of each track.
fn setup() -> Option<Setup> {
    let tools = find_tools().ok()?;
    let root = tempdir().unwrap();
    let library = Library::open(&root.path().join("data")).unwrap();
    let id = lock(&library.database)
        .unwrap()
        .insert_stream(&NewStream {
            video_id: STREAM.to_string(),
            title: "Example TV -An Archive-".to_string(),
            channel_id: Some("UCexample".to_string()),
            channel_name: Some("The Channel".to_string()),
            thumbnail_url: None,
            video_itag: Some(VIDEO_ITAG),
            audio_itag: AUDIO_ITAG,
            fragment_len: SECONDS,
            registered_at: 0,
        })
        .unwrap();
    library
        .set_program(
            STREAM,
            &NewProgram {
                short_name: "Example TV".to_string(),
                channel_id: None,
                name_template: DEFAULT_TEMPLATE.to_string(),
                addition_suffix: DEFAULT_SUFFIX.to_string(),
                artist: None,
                content_date: Some("2026-01-01".to_string()),
                description: None,
                audio_language: Some("jpn".to_string()),
                output_dir: "Example TV".to_string(),
            },
        )
        .unwrap();
    let video = generate(
        &tools.ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=64x64:r=10:d=8",
            "-c:v",
            "mpeg4",
        ],
        &root.path().join("v.mkv"),
    );
    let audio = generate(
        &tools.ffmpeg,
        &["-f", "lavfi", "-i", "sine=f=440:d=8", "-c:a", "aac"],
        &root.path().join("a.m4a"),
    );
    store_fragment(&library, id, VIDEO_ITAG, &video);
    store_fragment(&library, id, AUDIO_ITAG, &audio);
    Some(Setup {
        root,
        library,
        tools,
    })
}

async fn plex(found: bool) -> MockServer {
    let server = MockServer::start().await;
    let files = if found {
        json!([{"Media": [{"Part": [{"file": format!("/media/{NAME}/{NAME}.mp4")}]}]}])
    } else {
        json!([])
    };
    Mock::given(method("GET"))
        .and(path_regex("/refresh$"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("/all$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"MediaContainer": {"Metadata": files}})),
        )
        .mount(&server)
        .await;
    server
}

/// Returns the language a file's audio track is tagged with.
fn audio_language(setup: &Setup, file: &Path) -> String {
    let output = Command::new(&setup.tools.ffprobe)
        .args(["-v", "error", "-select_streams", "a:0"])
        .args(["-show_entries", "stream_tags=language", "-of", "csv=p=0"])
        .arg(file)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[tokio::test]
async fn an_export_leaves_a_complete_folder() {
    let Some(setup) = setup() else {
        return;
    };

    let report = build(&setup, draft(&setup)).await;

    assert_eq!(report.name, NAME);
    assert!((report.duration - 6.0).abs() < 0.11);
    let file = |suffix: &str| report.folder.join(format!("{NAME}{suffix}"));
    for suffix in [".mp4", ".jpg", "-fanart.jpg", ".info.json", ".nfo"] {
        assert!(file(suffix).exists(), "{suffix}");
    }
    assert_eq!(
        fs::read(file(".jpg")).unwrap(),
        fs::read(file("-fanart.jpg")).unwrap()
    );
    let nfo = fs::read_to_string(file(".nfo")).unwrap();
    assert!(nfo.contains("<runtime>1</runtime>"), "{nfo}");
    assert!(nfo.contains("<uniqueid type=\"dalsegno\""), "{nfo}");
    assert_eq!(audio_language(&setup, &file(".mp4")), "jpn");
    let names: Vec<_> = fs::read_dir(&report.folder).unwrap().collect();
    assert_eq!(names.len(), 5);
}

#[tokio::test]
async fn an_export_turns_the_draft_into_the_clip_with_how_to_make_it_again() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    let report = build(&setup, id).await;

    let database = lock(&setup.library.database).unwrap();
    let clip = database.clip(id).unwrap().unwrap();
    assert_eq!(report.clip_id, id);
    assert_eq!(
        (clip.clip.sq_first, clip.clip.sq_last),
        (START_SQ, START_SQ)
    );
    assert_eq!(clip.clip.duration, 6.0);
    assert!(clip.clip.metadata.contains("Only the part added"));
    assert!(clip.clip.metadata.contains(&NAMED_AT.to_string()));
    assert!(clip.clip.metadata.contains("\"audio_language\":\"jpn\""));
    assert_eq!(
        clip.output_path.as_deref(),
        Some(report.folder.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn an_export_keeps_both_boundaries_as_known_answers() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    build(&setup, id).await;

    let boundaries = lock(&setup.library.database)
        .unwrap()
        .clip_boundaries(id)
        .unwrap();
    let edges: Vec<_> = boundaries
        .iter()
        .map(|row| (row.boundary.edge, row.boundary.time))
        .collect();
    assert_eq!(edges, [("start", STREAM_TIME), ("end", STREAM_TIME + 6.0)]);
}

#[tokio::test]
async fn a_built_clip_is_not_built_again() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    build(&setup, id).await;

    let again = export_stored(&setup, id, &built(), None).await;

    assert!(matches!(again, Err(AcquireError::InvalidRequest(_))));
}

/// Makes the free space of every directory whatever `free` holds, which a test can change.
fn with_free_space(setup: &mut Setup, free: &Arc<AtomicU64>) {
    let free = Arc::clone(free);
    setup.library.disk =
        DiskSpace::reading(move |_| Ok(free.load(Ordering::SeqCst)), WATCH_INTERVAL);
}

#[tokio::test]
async fn the_proposal_says_how_much_space_the_export_needs() {
    let Some(mut setup) = setup() else {
        return;
    };
    with_free_space(&mut setup, &Arc::new(AtomicU64::new(PLENTY)));
    let id = draft(&setup);

    let space = export_proposal(&setup.library, id, &ExportRequest::default(), ZONE)
        .unwrap()
        .space;

    assert_eq!(
        (space.free, space.reserve),
        (PLENTY, RECORDING_RESERVE_BYTES)
    );
    assert!(space.enough);
    assert!(space.needed > 0 && space.needed < PLENTY);
}

#[tokio::test]
async fn an_export_is_refused_when_the_disk_is_short_of_the_reserve() {
    let Some(mut setup) = setup() else {
        return;
    };
    let free = Arc::new(AtomicU64::new(RECORDING_RESERVE_BYTES));
    with_free_space(&mut setup, &free);
    let id = draft(&setup);

    let result = export_stored(&setup, id, &built(), None).await;

    assert!(
        matches!(result, Err(AcquireError::NoSpace { .. })),
        "{result:?}"
    );
    let proposal = export_proposal(&setup.library, id, &ExportRequest::default(), ZONE).unwrap();
    assert!(!proposal.space.enough);
    assert!(!setup.library.work.join(format!("clip-{id}")).exists());
}

#[tokio::test]
async fn an_export_stops_when_the_space_runs_out_while_it_runs() {
    let Some(mut setup) = setup() else {
        return;
    };
    let free = Arc::new(AtomicU64::new(PLENTY));
    with_free_space(&mut setup, &free);
    let id = draft(&setup);
    let directory = setup.library.work.join(format!("clip-{id}"));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("video.webm"), b"half").unwrap();
    let ensure = Using(async |_: &StreamRow, _, _, _| {
        free.store(1024, Ordering::SeqCst);
        std::future::pending().await
    });

    let result = export_with(
        &setup.library,
        &setup.tools,
        &ExportTarget {
            clip: id,
            request: built(),
        },
        None,
        ZONE,
        &ensure,
        &|_: f64| {},
    )
    .await;

    assert!(
        matches!(result, Err(AcquireError::SpaceRanOut { .. })),
        "{result:?}"
    );
    assert!(!directory.exists());
}

#[tokio::test]
async fn a_failed_build_leaves_no_work_directory_and_keeps_the_fragments() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    let directory = setup.library.work.join(format!("clip-{id}"));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("audio.m4a"), b"half").unwrap();
    let ensure = Using(async |_: &StreamRow, _, _, _| Err(AcquireError::Task));

    let result = export_with(
        &setup.library,
        &setup.tools,
        &ExportTarget {
            clip: id,
            request: built(),
        },
        None,
        ZONE,
        &ensure,
        &|_: f64| {},
    )
    .await;

    assert!(matches!(result, Err(AcquireError::Task)));
    assert!(!directory.exists());
    assert!(setup.library.store.contains(1, VIDEO_ITAG, START_SQ));
    assert!(setup.library.store.contains(1, AUDIO_ITAG, START_SQ));
}

#[tokio::test]
async fn a_successful_build_keeps_its_work_directory() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    let report = build(&setup, id).await;

    assert!(
        report
            .folder
            .starts_with(setup.library.work.join(format!("clip-{id}")))
    );
    assert!(report.folder.exists());
}

#[tokio::test]
async fn a_name_is_not_used_twice() {
    let Some(setup) = setup() else {
        return;
    };
    build(&setup, draft(&setup)).await;
    let other = draft_at(&setup, "addition", STREAM_TIME, STREAM_TIME + 5.0, None);

    let result = export_stored(&setup, other, &built(), None).await;

    assert!(matches!(result, Err(AcquireError::NameTaken(_))));
}

#[tokio::test]
async fn a_given_name_is_used() {
    let Some(setup) = setup() else {
        return;
    };
    let request = ExportRequest {
        name: Some("Mine (2026)".to_string()),
        ..built()
    };

    let report = export_stored(&setup, draft(&setup), &request, None)
        .await
        .unwrap();

    assert_eq!(report.built.unwrap().name, "Mine (2026)");
}

#[tokio::test]
async fn a_cycle_outside_its_air_time_is_blocked_until_overridden() {
    let Some(setup) = setup() else {
        return;
    };
    let version = {
        let database = lock(&setup.library.database).unwrap();
        database
            .connection()
            .execute(
                "INSERT INTO versions (program_id, stream_id, period_audio, anchor_time,
                                       anchor_at, first_seen_at, on_air_from_time)
                 VALUES (1, 1, 6.0, ?1, 0, 0, ?1)",
                params![STREAM_TIME + 1.0],
            )
            .unwrap();
        database.connection().last_insert_rowid()
    };
    let id = draft_at(
        &setup,
        "cycle",
        STREAM_TIME,
        STREAM_TIME + 6.0,
        Some(version),
    );

    let blocked = export_stored(&setup, id, &built(), None).await;
    let forced = ExportRequest {
        override_air_time: true,
        ..built()
    };
    let report = export_stored(&setup, id, &forced, None).await.unwrap();

    assert!(matches!(blocked, Err(AcquireError::InvalidRequest(_))));
    let name = report.built.unwrap().name;
    assert!(
        !name.contains('-'),
        "a first cycle is named by its date: {name}"
    );
}

#[tokio::test]
async fn the_proposal_shows_the_name_tags_and_poster() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    let proposal = export_proposal(&setup.library, id, &ExportRequest::default(), ZONE).unwrap();

    assert_eq!(proposal.kind, "addition");
    assert_eq!(proposal.name, NAME);
    assert_eq!(proposal.artist, "The Channel");
    assert_eq!(proposal.date, "2026-01-01");
    assert_eq!(proposal.poster_seconds, Some(3.0));
    assert_eq!((proposal.start, proposal.duration), (STREAM_TIME, 6.0));
    assert_eq!(proposal.named_at, NAMED_AT);
    assert_eq!(proposal.air, None);
    assert!(!proposal.name_taken);
}

#[tokio::test]
async fn a_stream_with_no_program_is_given_one_to_be_exported() {
    let Some(setup) = setup() else {
        return;
    };
    lock(&setup.library.database)
        .unwrap()
        .connection()
        .execute("UPDATE streams SET program_id = NULL", [])
        .unwrap();

    let report = build(&setup, draft(&setup)).await;

    assert!(report.name.starts_with("Example TV "), "{}", report.name);
}

#[tokio::test]
async fn an_export_near_the_end_needs_only_its_own_fragments() {
    let Some(setup) = setup() else {
        return;
    };
    let asked = std::sync::Mutex::new(Vec::new());
    let ensure = Using(async |_: &StreamRow, _, first, last| {
        asked.lock().unwrap().push((first, last));
        Ok(())
    });
    let id = draft(&setup);

    export_with(
        &setup.library,
        &setup.tools,
        &ExportTarget {
            clip: id,
            request: built(),
        },
        None,
        ZONE,
        &ensure,
        &|_| {},
    )
    .await
    .unwrap();

    let largest = asked.lock().unwrap().iter().map(|r| r.1).max().unwrap();
    assert_eq!(largest, START_SQ, "6 s fits in one 8-second fragment");
}

#[tokio::test]
async fn a_folder_that_leaves_the_library_is_not_recorded() {
    let Some(setup) = setup() else {
        return;
    };
    let program = NewProgram {
        short_name: "Example".to_string(),
        channel_id: None,
        name_template: DEFAULT_TEMPLATE.to_string(),
        addition_suffix: DEFAULT_SUFFIX.to_string(),
        artist: None,
        content_date: None,
        description: None,
        audio_language: None,
        output_dir: "../elsewhere".to_string(),
    };

    let result = setup.library.set_program(STREAM, &program);

    assert!(matches!(result, Err(AcquireError::Name(_))));
}

#[tokio::test]
async fn an_exported_clip_is_held_on_both_tracks() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    build(&setup, id).await;

    let database = lock(&setup.library.database).unwrap();
    let holds: i64 = database
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM retention_holds WHERE clip_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(holds, 2);
}

#[tokio::test]
async fn an_export_moves_the_folder_and_plex_confirms_it() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    let server = plex(true).await;
    let request = ExportRequest {
        publish: true,
        ..built()
    };

    let report = export_stored(
        &setup,
        id,
        &request,
        Some(&destination(&setup, Some(&server))),
    )
    .await
    .unwrap();

    let published = report.published.unwrap();
    assert_eq!(published.plex.as_deref(), Some("confirmed"));
    assert!(published.target.join(format!("{NAME}.mp4")).exists());
    assert!(!report.built.unwrap().folder.exists());
    let database = lock(&setup.library.database).unwrap();
    let clip = database.clip(id).unwrap().unwrap();
    assert_eq!(clip.plex_status, PlexStatus::Confirmed);
    assert_eq!(
        clip.output_path.as_deref(),
        Some(published.target.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn a_built_clip_is_published_by_exporting_it_again() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    let folder = build(&setup, id).await.folder;
    assert!(is_built_only(&setup.library, id).unwrap());
    let request = ExportRequest {
        publish: true,
        ..built()
    };

    let report = export_stored(&setup, id, &request, Some(&destination(&setup, None)))
        .await
        .unwrap();

    assert_eq!(report.built, None);
    let published = report.published.unwrap();
    assert!(published.target.join(format!("{NAME}.mp4")).exists());
    assert!(!folder.exists());
    assert!(!is_built_only(&setup.library, id).unwrap());
    let again = export_stored(&setup, id, &request, Some(&destination(&setup, None))).await;
    assert!(matches!(again, Err(AcquireError::InvalidRequest(_))));
}

#[tokio::test]
async fn publishing_without_a_library_is_refused_before_anything_is_built() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    let request = ExportRequest {
        publish: true,
        ..built()
    };

    let result = export_stored(&setup, id, &request, None).await;

    assert!(matches!(result, Err(AcquireError::InvalidRequest(_))));
    let state = lock(&setup.library.database)
        .unwrap()
        .clip_status(id)
        .unwrap()
        .unwrap()
        .state;
    assert_eq!(state, dalsegno_store::clips::ClipState::Draft);
}

#[tokio::test]
async fn a_poster_outside_the_cut_is_refused_before_anything_is_built() {
    let Some(setup) = setup() else {
        return;
    };
    let request = ExportRequest {
        poster_seconds: Some(6.0),
        ..built()
    };

    let result = export_stored(&setup, draft(&setup), &request, None).await;

    assert!(matches!(result, Err(AcquireError::InvalidRequest(_))));
}

#[tokio::test]
async fn a_poster_frame_is_read_from_stored_video() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);

    let poster = setup
        .library
        .poster_frame(&setup.tools, id, 1.0)
        .await
        .unwrap();
    let outside = setup.library.poster_frame(&setup.tools, id, 7.0).await;

    assert_eq!(&poster[..2], [0xFF, 0xD8], "a JPEG");
    assert!(matches!(outside, Err(AcquireError::InvalidRequest(_))));
}

fn publishing(setup: &Setup, clip: i64, plex: Option<&MockServer>) -> PublishRequest {
    let destination = destination(setup, plex);
    PublishRequest {
        clip,
        library_root: destination.library_root,
        ownership: destination.ownership,
        plex: destination.plex,
    }
}

#[tokio::test]
async fn publishing_twice_is_safe() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    build(&setup, id).await;
    let job = publishing(&setup, id, None);

    setup.library.publish(&job).await.unwrap();
    let again = setup.library.publish(&job).await.unwrap();

    assert!(again.already_there);
}

#[tokio::test]
async fn plex_not_listing_the_file_is_reported_as_failed() {
    let Some(setup) = setup() else {
        return;
    };
    let id = draft(&setup);
    build(&setup, id).await;
    let server = plex(false).await;

    let published = setup
        .library
        .publish_with(
            &publishing(&setup, id, Some(&server)),
            std::time::Duration::ZERO,
            2,
        )
        .await
        .unwrap();

    assert_eq!(published.plex.as_deref(), Some("failed"));
    let database = lock(&setup.library.database).unwrap();
    let clip = database.clip(id).unwrap().unwrap();
    assert_eq!(clip.plex_status, PlexStatus::Failed);
}

#[tokio::test]
async fn publishing_an_unknown_clip_fails() {
    let Some(setup) = setup() else {
        return;
    };

    let result = setup.library.publish(&publishing(&setup, 99, None)).await;

    assert!(matches!(result, Err(AcquireError::NoClip(99))));
}

/// The start of the addition the operator cut by hand, and its length.
const HAND_CUT_START_SQ: u64 = 2_558_035;
const HAND_CUT_LAST_SQ: u64 = 2_558_889;
const HAND_CUT_SECONDS: f64 = 4_131.85;
const HAND_CUT_DATETIME: &str = "20261030-2356";
/// Measured on the hand cut against its fragments: the last packet was already cut short.
const MAX_AUDIO_PACKETS_APART: usize = 1;

/// Returns each packet's checksum, which ignores its container.
fn packet_hashes(ffmpeg: &Path, file: &Path, stream: &str) -> Vec<String> {
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-map", stream, "-c", "copy", "-f", "framemd5", "-"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.rsplit(',').next())
        .map(|hash| hash.trim().to_string())
        .collect()
}

fn find_hand_cut(fixtures: &Path) -> PathBuf {
    let is_it = |name: &str| name.contains(HAND_CUT_DATETIME);
    let folder = fs::read_dir(fixtures)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains(HAND_CUT_DATETIME)
        })
        .expect("hand cut")
        .path();
    fs::read_dir(folder)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().is_some_and(|ext| ext == "mp4") && is_it(&path.to_string_lossy())
        })
        .expect("hand cut mp4")
}

// This is the exit of the milestone: the tool makes what the manual process made.
#[tokio::test]
async fn a_cut_from_real_fragments_equals_the_cut_made_by_hand() {
    require_fixtures!();
    let fixtures = dalsegno_test_support::fixtures_dir().unwrap();
    let Some(setup) = setup() else {
        return;
    };
    lock(&setup.library.database)
        .unwrap()
        .connection()
        .execute("UPDATE streams SET fragment_len = 5.0", [])
        .unwrap();
    for itag in [VIDEO_ITAG, AUDIO_ITAG] {
        store_range(
            &setup.library,
            &fixtures,
            itag,
            HAND_CUT_START_SQ,
            HAND_CUT_LAST_SQ,
        );
    }
    let start = lock(&setup.library.database)
        .unwrap()
        .fragments_in_range(1, AUDIO_ITAG, HAND_CUT_START_SQ, HAND_CUT_START_SQ)
        .unwrap()[0]
        .stream_time;
    let id = draft_at(&setup, "addition", start, start + HAND_CUT_SECONDS, None);

    let report = build(&setup, id).await;

    let ours = report.folder.join(format!("{NAME}.mp4"));
    let theirs = find_hand_cut(&fixtures);
    let hashes = |file: &Path, stream: &str| packet_hashes(&setup.tools.ffmpeg, file, stream);
    let (our_video, their_video) = (hashes(&ours, "0:v"), hashes(&theirs, "0:v"));
    let first_difference = our_video.iter().zip(&their_video).position(|(a, b)| a != b);
    assert_eq!(
        (first_difference, our_video.len()),
        (None, their_video.len()),
        "packets of the video"
    );
    let (our_audio, their_audio) = (hashes(&ours, "0:a"), hashes(&theirs, "0:a"));
    let same = our_audio
        .iter()
        .zip(&their_audio)
        .filter(|(a, b)| a == b)
        .count();
    assert!(
        their_audio.len() - same <= MAX_AUDIO_PACKETS_APART,
        "{same} of {} and {}",
        their_audio.len(),
        our_audio.len()
    );
}

/// The first fragment of the saved 10/24 version.
const VERSION_START_SQ: u64 = 2_453_470;
/// Fragments from there to the black that opens the worked example, and one cycle on.
const FIRST_BLACK_OFFSET: u64 = 33;
const LATER_BLACK_OFFSET: u64 = 7_563;
const BLACK_REACH: u64 = 4;
const AUDIO_PERIOD: f64 = 37_648.7;
const VIDEO_PERIOD: f64 = 37_649.067;

async fn black_near(setup: &Setup, fixtures: &Path, centre: u64) -> Vec<Interval> {
    let first = centre - BLACK_REACH;
    let joined = setup.root.path().join(format!("black-{centre}.webm"));
    let bytes: Vec<u8> = (first..=centre + BLACK_REACH)
        .flat_map(|sq| fs::read(fixtures.join("frag-248").join(sq.to_string())).unwrap())
        .collect();
    fs::write(&joined, bytes).unwrap();
    let start = read_timing(&fs::read(fixtures.join("frag-248").join(first.to_string())).unwrap())
        .unwrap()
        .start_time;
    parse_black(&setup.tools.detect_black(&joined).await.unwrap())
        .iter()
        .map(|interval| Interval {
            start: interval.start + start,
            end: interval.end + start,
        })
        .collect()
}

#[tokio::test]
async fn the_period_from_real_black_matches_the_measured_one() {
    require_fixtures!();
    let fixtures = dalsegno_test_support::fixtures_dir().unwrap();
    let Some(setup) = setup() else {
        return;
    };

    let first = black_near(&setup, &fixtures, VERSION_START_SQ + FIRST_BLACK_OFFSET).await;
    let later = black_near(&setup, &fixtures, VERSION_START_SQ + LATER_BLACK_OFFSET).await;

    println!("first {first:?}\nlater {later:?}");
    let refined = refine_period(&first, &later, AUDIO_PERIOD).expect("agreeing black");
    println!("{refined:?}");
    assert!((refined.period - VIDEO_PERIOD).abs() < 0.02, "{refined:?}");
    assert!(refined.agreeing >= 2, "{refined:?}");
}

/// A boundary of the saved 10/24 version, where black and silence fall together.
const CANDIDATE_CENTRE_SQ: u64 = VERSION_START_SQ + FIRST_BLACK_OFFSET;
const CANDIDATE_REACH: u64 = 4;

fn store_range(library: &Library, fixtures: &Path, itag: u32, first: u64, last: u64) {
    for sq in first..=last {
        let bytes = fs::read(fixtures.join(format!("frag-{itag}")).join(sq.to_string())).unwrap();
        let timing = read_timing(&bytes).unwrap();
        library.store.write(1, itag, sq, &bytes).unwrap();
        lock(&library.database)
            .unwrap()
            .put_fragment(&FragmentRow {
                stream_id: 1,
                itag,
                sq,
                stream_time: timing.start_time,
                duration: timing.duration.unwrap_or(5.0),
                size: bytes.len() as u64,
                fetched_at: 0,
            })
            .unwrap();
    }
}

/// A piece of the hand cut that closes on a card in silence, as a person judged it. Fragments
/// around its end, and how far from the start of the cut that end lies.
const PIECE_END_SQ: u64 = 2_558_703;
const PIECE_END_REACH: u64 = 8;
const PIECE_SECONDS: f64 = 3_340.3;
/// Close enough to leave out the next video, whose first frame comes 0.03 s after this end.
const PIECE_END_TOLERANCE: f64 = 0.1;

#[tokio::test]
async fn the_end_of_a_piece_closing_in_silence_is_a_candidate() {
    require_fixtures!();
    let fixtures = dalsegno_test_support::fixtures_dir().unwrap();
    let Some(setup) = setup() else {
        return;
    };
    lock(&setup.library.database)
        .unwrap()
        .connection()
        .execute("UPDATE streams SET fragment_len = 5.0", [])
        .unwrap();
    let (first, last) = (
        PIECE_END_SQ - PIECE_END_REACH,
        PIECE_END_SQ + PIECE_END_REACH,
    );
    store_range(&setup.library, &fixtures, VIDEO_ITAG, first, last);
    store_range(&setup.library, &fixtures, AUDIO_ITAG, first, last);
    let bytes = fs::read(
        fixtures
            .join("frag-248")
            .join(HAND_CUT_START_SQ.to_string()),
    )
    .unwrap();
    let truth = read_timing(&bytes).unwrap().start_time + PIECE_SECONDS;
    let ensure = async |_: &StreamRow, _, _, _| Ok(());

    let report = candidates_with(&setup.library, &setup.tools, STREAM, truth, ensure)
        .await
        .unwrap();

    let nearest = report
        .ends
        .iter()
        .map(|end| (end.time - truth).abs())
        .min_by(f64::total_cmp);
    assert!(
        nearest.is_some_and(|distance| distance <= PIECE_END_TOLERANCE),
        "{:?}",
        report.ends
    );
}

#[tokio::test]
async fn candidates_from_real_fragments_rank_and_offer_keyframes() {
    require_fixtures!();
    let fixtures = dalsegno_test_support::fixtures_dir().unwrap();
    let Some(setup) = setup() else {
        return;
    };
    lock(&setup.library.database)
        .unwrap()
        .connection()
        .execute("UPDATE streams SET fragment_len = 5.0", [])
        .unwrap();
    let (first, last) = (
        CANDIDATE_CENTRE_SQ - CANDIDATE_REACH,
        CANDIDATE_CENTRE_SQ + CANDIDATE_REACH,
    );
    store_range(&setup.library, &fixtures, VIDEO_ITAG, first, last);
    store_range(&setup.library, &fixtures, AUDIO_ITAG, first, last);
    let time = lock(&setup.library.database)
        .unwrap()
        .fragments_in_range(1, AUDIO_ITAG, CANDIDATE_CENTRE_SQ, CANDIDATE_CENTRE_SQ)
        .unwrap()[0]
        .stream_time;
    let ensure = async |_: &StreamRow, _, _, _| Ok(());

    let report = candidates_with(&setup.library, &setup.tools, STREAM, time, ensure)
        .await
        .unwrap();

    println!("{report:#?}");
    assert!(!report.starts.is_empty());
    assert!(!report.ends.is_empty());
    assert!(report.contact_sheet.exists());
    let frames: Vec<u64> = report.starts.iter().map(|c| c.keyframe.sq).collect();
    assert!(frames.iter().all(|sq| (first..=last).contains(sq)));
    assert_eq!(report.starts[0].evidence, Evidence::Both);
}
