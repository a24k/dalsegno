//! Exporting a draft clip: what is proposed for it, the cut, and the move into the library
//! (FR-U5, FR-E5, FR-E8, FR-E14). The clip keeps its ID, and turns `exported` once its folder
//! is built.

use super::candidates::Ensure;
use super::cut::{
    AirTime, Assembler, CutReport, CutRequest, SPARE_FRAGMENTS, TagEdits, check_length,
    clip_directory, expected_fragments, is_inside_cut, poster_seconds, prepare,
};
use super::editor::{Edge, EdgeReport, Fetching, editor_state, is_period_current};
use super::publish::{PlexTarget, PublishReport, PublishRequest};
use super::space::{SpaceCheck, space_check, space_ran_out};
use super::work::ExportWork;
use crate::acquisition::{Acquisition, Library};
use crate::error::AcquireError;
use crate::fetch::lock;
use crate::lifecycle::ensure_program;
use crate::notify::EXPORT as EXPORT_POST;
use crate::time::now_ms;
use crate::zone::local_time;
use chrono_tz::Tz;
use dalsegno_core::export::{CutError, ExportKind, check_air_time};
use dalsegno_io::ffmpeg::Ffmpeg;
use dalsegno_io::transfer::Ownership;
use dalsegno_store::clips::{
    ClipKind, ClipRow, ClipState, ClipStatus, FinishedExport, NewBoundary, NewClip, PlexStatus,
};
use dalsegno_store::database::Database;
use dalsegno_store::jobs::{JobClass, NewJob};
use dalsegno_store::programs::ProgramRow;
use dalsegno_store::status::VersionStatus;
use dalsegno_store::streams::StreamRow;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The kind of the job that exports a clip.
pub const EXPORT: &str = "export";
const MILLIS_PER_SECOND: f64 = 1000.0;
/// How often the fetch reports the fragments that have arrived.
const FETCH_REPORT_INTERVAL: Duration = Duration::from_secs(2);

/// What a person chose for an export (FR-E8). What is not given is proposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportRequest {
    /// A name to use instead of the rendered one.
    #[serde(default)]
    pub name: Option<String>,
    /// Tags to use instead of the proposed ones.
    #[serde(default, flatten)]
    pub tags: TagEdits,
    /// Where the poster frame of an addition sits, in seconds from its start.
    #[serde(default)]
    pub poster_seconds: Option<f64>,
    /// Goes ahead with a cycle outside the time its version was on air (FR-E5).
    #[serde(default)]
    pub override_air_time: bool,
    /// Goes ahead with a cycle that is not one period long.
    #[serde(default)]
    pub accept_length: bool,
    /// Moves the folder into the library and asks Plex, rather than stopping in the work area.
    #[serde(default = "publishes")]
    pub publish: bool,
}

fn publishes() -> bool {
    true
}

impl Default for ExportRequest {
    fn default() -> Self {
        Self {
            name: None,
            tags: TagEdits::default(),
            poster_seconds: None,
            override_air_time: false,
            accept_length: false,
            publish: true,
        }
    }
}

/// The stored target of an export job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportTarget {
    /// Clip row ID.
    pub clip: i64,
    /// What was chosen.
    pub request: ExportRequest,
}

impl ExportTarget {
    /// Returns the job.
    pub fn job(&self) -> Result<NewJob, AcquireError> {
        Ok(NewJob {
            kind: EXPORT.to_string(),
            class: JobClass::Ffmpeg,
            target: serde_json::to_string(self).map_err(|_| AcquireError::Task)?,
        })
    }

    /// Reads a stored target.
    pub fn parse(target: &str) -> Option<Self> {
        serde_json::from_str(target).ok()
    }
}

/// Where exported folders go.
#[derive(Debug, Clone)]
pub struct Destination {
    /// Library root.
    pub library_root: PathBuf,
    /// Owner and mode of what arrives.
    pub ownership: Ownership,
    /// Plex, when it is set up.
    pub plex: Option<PlexTarget>,
}

/// Whether a cycle lies in the time its version was on air (FR-E5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AirCheck {
    /// When the version went on air, in stream time.
    pub from: f64,
    /// When it was superseded, if it was.
    pub until: Option<f64>,
    /// Whether the cut lies inside.
    pub passes: bool,
}

/// What an export of a draft would make, before anything is fetched.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportProposal {
    /// `first_cycle`, `cycle` or `addition`, which decides the form of the name.
    pub kind: &'static str,
    /// Folder and file name.
    pub name: String,
    /// The `title` tag.
    pub title: String,
    /// The `artist` tag.
    pub artist: String,
    /// The `date` tag.
    pub date: String,
    /// The `description` tag.
    pub description: String,
    /// Where an addition's poster sits, in seconds from its start. A cycle uses the thumbnail.
    pub poster_seconds: Option<f64>,
    /// Start of the cut, in stream time.
    pub start: f64,
    /// Length, in seconds.
    pub duration: f64,
    /// The period a cycle should last, in seconds; none for an addition.
    pub period: Option<f64>,
    /// The moment the name refers to, in Unix seconds.
    pub named_at: i64,
    /// The air-time check of a cycle cut from a version.
    pub air: Option<AirCheck>,
    /// Whether a clip already has this name, which blocks the export.
    pub name_taken: bool,
    /// Whether the disk has room for the export, with the reserve kept for recording.
    pub space: SpaceCheck,
}

/// What an export did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportReport {
    /// Clip row ID.
    pub clip: i64,
    /// The folder built in the work area, when this run built it.
    pub built: Option<CutReport>,
    /// The move into the library, when this run made it.
    pub published: Option<PublishReport>,
}

/// A draft, worked out into a cut.
struct DraftPlan {
    row: StreamRow,
    program: ProgramRow,
    start_sq: u64,
    start: f64,
    cut: CutRequest,
    air: Option<AirCheck>,
}

fn kind_name(kind: ExportKind) -> &'static str {
    match kind {
        ExportKind::FirstCycle => "first_cycle",
        ExportKind::Cycle => "cycle",
        ExportKind::Addition => "addition",
    }
}

/// Dates a stream time from the latest head the follower saw, in Unix seconds.
fn unix_seconds_at(database: &Database, stream_id: i64, time: f64) -> Result<i64, AcquireError> {
    let sample = database
        .latest_head_sample(stream_id)?
        .ok_or(AcquireError::InvalidRequest(
            "the stream has not been followed, so the cut cannot be dated",
        ))?;
    let at_ms = sample.observed_at as f64 - (sample.head_time - time) * MILLIS_PER_SECOND;
    Ok((at_ms / MILLIS_PER_SECOND).round() as i64)
}

/// The period a cycle clip should last: the one measured from its start when that is current,
/// else its version's stored one. An addition has none.
fn cycle_period(
    library: &Library,
    clip: &ClipStatus,
    kind: ExportKind,
    version: Option<&VersionStatus>,
) -> Option<f64> {
    if kind == ExportKind::Addition {
        return None;
    }
    let measured = library
        .period_report(clip.id)
        .filter(|report| is_period_current(Some(report), clip.start.unwrap_or(0.0)))
        .map(|report| report.video.map_or(report.audio, |video| video.period));
    measured.or_else(|| version.map(|version| version.period_video.unwrap_or(version.period_audio)))
}

fn clip_status(database: &Database, id: i64) -> Result<ClipStatus, AcquireError> {
    database
        .clip_status(id)?
        .ok_or(AcquireError::NotFound("clip"))
}

fn air_check(kind: ExportKind, air: Option<AirTime>, start: f64, end: f64) -> Option<AirCheck> {
    match (kind, air) {
        (ExportKind::Addition, _) | (_, None) => None,
        (ExportKind::FirstCycle | ExportKind::Cycle, Some(air)) => Some(AirCheck {
            from: air.from,
            until: air.until,
            passes: check_air_time(start, end, air.from, air.until).is_ok(),
        }),
    }
}

/// Works a draft out into a cut: its keyframe, length, kind of name and air time.
fn plan_draft(
    library: &Library,
    database: &Database,
    clip: &ClipStatus,
    request: &ExportRequest,
    zone: Tz,
) -> Result<DraftPlan, AcquireError> {
    let (Some(start), Some(end)) = (clip.start, clip.end) else {
        return Err(AcquireError::InvalidRequest("the clip has been exported"));
    };
    let row = database
        .stream(clip.stream_id)?
        .ok_or(AcquireError::NotFound("stream"))?;
    let first = database
        .fragment_row_at_time(clip.stream_id, row.stream.audio_itag, start)?
        .ok_or(AcquireError::InvalidRequest(
            "no stored audio places this time",
        ))?;
    let version = match clip.version_id {
        Some(id) => Some(
            database
                .version_status(id)?
                .ok_or(AcquireError::NotFound("version"))?,
        ),
        None => None,
    };
    let kind = match (clip.kind, &version) {
        (ClipKind::Addition, _) => ExportKind::Addition,
        (ClipKind::Cycle, Some((_, true))) => ExportKind::FirstCycle,
        (ClipKind::Cycle, _) => ExportKind::Cycle,
    };
    let named_time = match (kind, &version) {
        (ExportKind::FirstCycle | ExportKind::Cycle, Some((version, _))) => version.on_air_from,
        _ => first.stream_time,
    };
    let period = cycle_period(
        library,
        clip,
        kind,
        version.as_ref().map(|(version, _)| version),
    );
    let air_time = version.as_ref().map(|(version, _)| AirTime {
        from: version.on_air_from,
        until: version.on_air_until,
    });
    let cut = CutRequest {
        kind,
        duration: end - first.stream_time,
        named_at: unix_seconds_at(database, clip.stream_id, named_time)?,
        zone,
        air_time,
        override_air_time: request.override_air_time,
        period,
        accept_length: request.accept_length,
        tags: request.tags.clone(),
        poster_seconds: request.poster_seconds,
        name: request.name.clone(),
    };
    Ok(DraftPlan {
        program: ensure_program(database, &row)?,
        row,
        start_sq: first.sq,
        start: first.stream_time,
        air: air_check(kind, air_time, first.stream_time, end),
        cut,
    })
}

/// Proposes the name, tags and poster of a draft's export, with what `request` already chose
/// in place of the proposals. Names and dates are those of `zone`.
pub fn export_proposal(
    library: &Library,
    clip_id: i64,
    request: &ExportRequest,
    zone: Tz,
) -> Result<ExportProposal, AcquireError> {
    let database = lock(&library.database)?;
    let clip = clip_status(&database, clip_id)?;
    if clip.state != ClipState::Draft {
        return Err(AcquireError::InvalidRequest("the clip has been exported"));
    }
    let plan = plan_draft(library, &database, &clip, request, zone)?;
    let (name, tags) = prepare(&plan.cut, &plan.program, &plan.row)?;
    let cut = &plan.cut;
    let space = draft_space(library, &database, &plan)?;
    Ok(ExportProposal {
        kind: kind_name(cut.kind),
        name_taken: database.clip_by_name(&name.name)?.is_some(),
        name: name.name,
        title: tags.title,
        artist: tags.artist,
        date: tags.date,
        description: tags.description,
        poster_seconds: (cut.kind == ExportKind::Addition).then(|| poster_seconds(cut)),
        start: plan.start,
        duration: cut.duration,
        period: cut.period,
        named_at: cut.named_at,
        air: plan.air,
        space,
    })
}

/// The space the export of a planned draft needs: the fragments from its start to its last.
fn draft_space(
    library: &Library,
    database: &Database,
    plan: &DraftPlan,
) -> Result<SpaceCheck, AcquireError> {
    let last = plan
        .start_sq
        .saturating_add(expected_fragments(&plan.cut, &plan.row));
    let itags: Vec<u32> = plan
        .row
        .stream
        .video_itag
        .into_iter()
        .chain([plan.row.stream.audio_itag])
        .collect();
    space_check(
        library,
        database,
        plan.row.id,
        &itags,
        (plan.start_sq, last),
    )
}

/// The folder a built but unpublished clip waits in.
fn work_folder(library: &Library, clip: &ClipRow) -> PathBuf {
    clip_directory(library, clip.id).join(&clip.clip.name)
}

/// Whether an exported clip still waits in the work area.
fn is_waiting(library: &Library, clip: &ClipRow) -> bool {
    clip.output_path.as_deref().map(Path::new) == Some(work_folder(library, clip).as_path())
}

/// Whether a clip was built but not yet moved into the library.
pub fn is_built_only(library: &Library, clip_id: i64) -> Result<bool, AcquireError> {
    let row = lock(&library.database)?.clip(clip_id)?;
    Ok(row.is_some_and(|row| is_waiting(library, &row)))
}

fn check_exported(
    library: &Library,
    database: &Database,
    clip_id: i64,
    request: &ExportRequest,
) -> Result<(), AcquireError> {
    let row = database
        .clip(clip_id)?
        .ok_or(AcquireError::NoClip(clip_id))?;
    match (is_waiting(library, &row), request.publish) {
        (true, true) => Ok(()),
        (true, false) => Err(AcquireError::InvalidRequest("the clip is already built")),
        (false, _) => Err(AcquireError::InvalidRequest(
            "the clip is already in the library",
        )),
    }
}

/// Checks that an export can start, so that a request that cannot succeed is refused before a
/// job is queued for it.
pub fn check_export(
    library: &Library,
    clip_id: i64,
    request: &ExportRequest,
    destination: Option<&Destination>,
    zone: Tz,
) -> Result<(), AcquireError> {
    if request.publish && destination.is_none() {
        return Err(AcquireError::InvalidRequest(
            "no library is set, so the clip can only be built",
        ));
    }
    let database = lock(&library.database)?;
    let clip = clip_status(&database, clip_id)?;
    if clip.state == ClipState::Exported {
        return check_exported(library, &database, clip_id, request);
    }
    let plan = plan_draft(library, &database, &clip, request, zone)?;
    let (name, _) = prepare(&plan.cut, &plan.program, &plan.row)?;
    if database.clip_by_name(&name.name)?.is_some() {
        return Err(AcquireError::NameTaken(name.name));
    }
    let is_poster_outside = request
        .poster_seconds
        .is_some_and(|seconds| !is_inside_cut(seconds, plan.cut.duration));
    if is_poster_outside {
        return Err(AcquireError::InvalidRequest(
            "the poster frame lies outside the cut",
        ));
    }
    if plan.air.is_some_and(|air| !air.passes) && !request.override_air_time {
        return Err(AcquireError::InvalidRequest(
            "the cut leaves the time its version was on air",
        ));
    }
    check_length(&plan.cut)?;
    let space = draft_space(library, &database, &plan)?;
    if space.enough {
        return Ok(());
    }
    Err(AcquireError::NoSpace {
        needed: space.needed,
        free: space.free,
    })
}

/// The boundaries confirmed by exporting a draft, each with the candidates shown for it.
fn confirmed_boundaries(
    library: &Library,
    clip: &ClipStatus,
    start: f64,
) -> Result<Vec<NewBoundary>, AcquireError> {
    let editor = editor_state(library, clip.id)?;
    let offered =
        |report: Option<EdgeReport>| report.and_then(|report| serde_json::to_string(&report).ok());
    Ok(vec![
        NewBoundary {
            edge: Edge::Start.as_str(),
            time: start,
            offered: offered(editor.start),
        },
        NewBoundary {
            edge: Edge::End.as_str(),
            time: clip.end.unwrap_or(start),
            offered: offered(editor.end),
        },
    ])
}

/// The clip as it will be recorded, before its last fragment is known.
fn clip_row(clip_id: i64, status: &ClipStatus, plan: &DraftPlan, sq_last: u64) -> ClipRow {
    let (cut, row) = (&plan.cut, &plan.row);
    ClipRow {
        id: clip_id,
        clip: NewClip {
            name: String::new(),
            kind: status.kind,
            stream_id: row.id,
            video_itag: row.stream.video_itag.unwrap_or_default(),
            audio_itag: row.stream.audio_itag,
            sq_first: plan.start_sq,
            sq_last,
            duration: cut.duration,
            metadata: String::new(),
            poster_time: (cut.kind == ExportKind::Addition).then(|| poster_seconds(cut)),
        },
        output_path: None,
        plex_status: PlexStatus::None,
    }
}

/// What `ensure` fetches, counted by the fragments of a range that are stored.
struct FetchWatch<'a> {
    library: &'a Library,
    stream_id: i64,
    tracks: [u32; 2],
    first: u64,
}

impl FetchWatch<'_> {
    /// The fragments stored in `first..=last`, on both tracks.
    fn present(&self, last: u64) -> Result<u64, AcquireError> {
        let database = lock(&self.library.database)?;
        let mut total = 0;
        for itag in self.tracks {
            total += database.count_fragments_in_range(self.stream_id, itag, self.first, last)?;
        }
        Ok(total)
    }

    /// The fragments `first..=last` lacks, on both tracks.
    fn missing(&self, last: u64) -> Result<u64, AcquireError> {
        let wanted = (last + 1).saturating_sub(self.first) * self.tracks.len() as u64;
        Ok(wanted.saturating_sub(self.present(last)?))
    }
}

/// Fetches `first..=last` on both tracks, reporting the share done every
/// [`FETCH_REPORT_INTERVAL`] while it runs. `already` is what was stored before the first fetch.
async fn fetch_reporting<E: Ensure>(
    watch: &FetchWatch<'_>,
    row: &StreamRow,
    ensure: &E,
    range: (u64, u64),
    reporting: (&ExportWork, u64, u64),
    progress: &(dyn Fn(f64) + Send + Sync),
) -> Result<(), AcquireError> {
    let (first, last) = range;
    let (work, already, counted_to) = reporting;
    let fetching = async {
        for itag in watch.tracks {
            ensure.ensure(row, itag, first, last).await?;
        }
        Ok(())
    };
    tokio::pin!(fetching);
    let mut ticker = tokio::time::interval(FETCH_REPORT_INTERVAL);
    loop {
        tokio::select! {
            result = &mut fetching => return result,
            _ = ticker.tick() => {
                let fetched = watch.present(counted_to)?.saturating_sub(already);
                progress(work.fraction(fetched, 0.0));
            }
        }
    }
}

/// Builds a draft's folder in the work area, and turns it into an exported clip.
async fn build_draft<E: Ensure>(
    library: &Library,
    tools: &Ffmpeg,
    clip_id: i64,
    request: &ExportRequest,
    zone: Tz,
    ensure: &E,
    progress: &(dyn Fn(f64) + Send + Sync),
) -> Result<CutReport, AcquireError> {
    let (status, plan, name, tags) = {
        let database = lock(&library.database)?;
        let status = clip_status(&database, clip_id)?;
        let plan = plan_draft(library, &database, &status, request, zone)?;
        let (name, tags) = prepare(&plan.cut, &plan.program, &plan.row)?;
        (status, plan, name, tags)
    };
    let row = &plan.row;
    let video_itag = row
        .stream
        .video_itag
        .ok_or_else(|| AcquireError::NoVideo(row.stream.video_id.clone()))?;
    let tracks = [video_itag, row.stream.audio_itag];
    let needed = plan
        .start_sq
        .saturating_add(expected_fragments(&plan.cut, row));
    let spare = needed.saturating_add(SPARE_FRAGMENTS);
    lock(&library.database)?.hold_draft(clip_id, row.id, tracks, plan.start_sq, spare)?;
    let watch = FetchWatch {
        library,
        stream_id: row.id,
        tracks,
        first: plan.start_sq,
    };
    let work = ExportWork {
        fetch: watch.missing(needed)?,
        build_seconds: plan.cut.duration,
    };
    let already = watch.present(spare)?;
    let reporting = (&work, already, spare);
    fetch_reporting(
        &watch,
        row,
        ensure,
        (plan.start_sq, needed),
        reporting,
        progress,
    )
    .await?;
    let base = clip_row(clip_id, &status, &plan, spare);
    let clip = ClipRow {
        clip: NewClip {
            name: name.name.clone(),
            metadata: json!({
                "title": tags.title,
                "artist": tags.artist,
                "date": tags.date,
                "description": tags.description,
                "audio_language": tags.audio_language,
                "named_at": plan.cut.named_at,
            })
            .to_string(),
            ..base.clip
        },
        ..base
    };
    let assembler = Assembler {
        library,
        tools,
        row,
    };
    let range = match assembler.plan(&clip, &plan.cut) {
        Err(AcquireError::Cut(CutError::ShortOfFragments { .. })) => {
            fetch_reporting(
                &watch,
                row,
                ensure,
                (needed + 1, spare),
                reporting,
                progress,
            )
            .await?;
            assembler.plan(&clip, &plan.cut)?
        }
        planned => planned?,
    };
    let clip = ClipRow {
        clip: NewClip {
            sq_last: range.sq_last,
            ..clip.clip
        },
        ..clip
    };
    progress(work.fraction(work.fetch, 0.0));
    let named_at = local_time(plan.cut.named_at, zone);
    let report = assembler
        .build(&clip, range, tags, named_at, &|seconds| {
            progress(work.fraction(work.fetch, seconds));
        })
        .await?;
    let boundaries = confirmed_boundaries(library, &status, plan.start)?;
    let output_path = report.folder.to_string_lossy().to_string();
    let finished = lock(&library.database)?.finish_export(
        clip_id,
        &FinishedExport {
            clip: &clip.clip,
            output_path: &output_path,
            boundaries: &boundaries,
            at: now_ms(),
        },
    );
    if !matches!(finished, Ok(true)) {
        // The folder belongs to no clip, so it would only be left to pile up.
        if let Err(error) = std::fs::remove_dir_all(&report.folder) {
            tracing::warn!(%error, "a folder no clip owns was not removed");
        }
    }
    match finished {
        Ok(true) => Ok(report),
        Ok(false) => Err(AcquireError::InvalidRequest("the clip has been exported")),
        Err(_) if lock(&library.database)?.clip_by_name(&name.name)?.is_some() => {
            Err(AcquireError::NameTaken(name.name))
        }
        Err(error) => Err(error.into()),
    }
}

/// Builds a draft while watching the disk: the build stops, and ffmpeg with it, when free space
/// falls under the reserve. A build that fails leaves nothing of its own in the work area.
async fn build_watched<E: Ensure>(
    library: &Library,
    tools: &Ffmpeg,
    clip_id: i64,
    request: &ExportRequest,
    zone: Tz,
    ensure: &E,
    progress: &(dyn Fn(f64) + Send + Sync),
) -> Result<CutReport, AcquireError> {
    let result = tokio::select! {
        built = build_draft(library, tools, clip_id, request, zone, ensure, progress) => built,
        error = space_ran_out(library) => Err(error),
    };
    if result.is_err() {
        remove_failed_build(library, clip_id);
    }
    result
}

/// Removes the clip's work directory after a failed build. A clip that is no longer a draft
/// was built by another run, so its folder is kept. Stored fragments are never touched.
fn remove_failed_build(library: &Library, clip_id: i64) {
    let is_draft = lock(&library.database)
        .ok()
        .and_then(|database| database.clip_status(clip_id).ok().flatten())
        .is_some_and(|clip| clip.state == ClipState::Draft);
    if !is_draft {
        return;
    }
    match std::fs::remove_dir_all(clip_directory(library, clip_id)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(%error, clip = clip_id, "the work directory of a failed build was not removed");
        }
        _ => {}
    }
}

/// Exports a clip through `ensure`: builds a draft, then publishes it when asked. A clip that
/// was built but not published is only published.
pub(crate) async fn export_with<E: Ensure>(
    library: &Library,
    tools: &Ffmpeg,
    target: &ExportTarget,
    destination: Option<&Destination>,
    zone: Tz,
    ensure: &E,
    progress: &(dyn Fn(f64) + Send + Sync),
) -> Result<ExportReport, AcquireError> {
    let (clip_id, request) = (target.clip, &target.request);
    check_export(library, clip_id, request, destination, zone)?;
    let state = clip_status(&*lock(&library.database)?, clip_id)?.state;
    let built = match state {
        ClipState::Draft => {
            Some(build_watched(library, tools, clip_id, request, zone, ensure, progress).await?)
        }
        ClipState::Exported => None,
    };
    let published = match destination.filter(|_| request.publish) {
        Some(destination) => Some(
            library
                .publish(&PublishRequest {
                    clip: clip_id,
                    library_root: destination.library_root.clone(),
                    ownership: destination.ownership,
                    plex: destination.plex.clone(),
                })
                .await?,
        ),
        None => None,
    };
    progress(1.0);
    Ok(ExportReport {
        clip: clip_id,
        built,
        published,
    })
}

impl Library {
    /// Queues the post that says how an export job ended: where the clip went, or why it
    /// failed (#93). The job's ID keeps a later export of the same clip from being taken for
    /// one already posted.
    pub fn post_export(
        &self,
        job: i64,
        clip_id: i64,
        outcome: Result<&ExportReport, &str>,
    ) -> Result<(), AcquireError> {
        let database = lock(&self.database)?;
        let clip = clip_status(&database, clip_id)?;
        let stream = database
            .stream(clip.stream_id)?
            .map(|row| row.stream.title)
            .unwrap_or_default();
        let (subject, body) = match outcome {
            Ok(report) => (
                format!("clip:{clip_id}:exported:{job}"),
                json!({
                    "stream": stream,
                    "name": clip.name,
                    "folder": report
                        .published
                        .as_ref()
                        .map(|published| published.target.display().to_string()),
                }),
            ),
            Err(error) => (
                format!("clip:{clip_id}:failed:{job}"),
                json!({ "stream": stream, "error": error }),
            ),
        };
        database.enqueue_notification(EXPORT_POST, &subject, &body.to_string(), now_ms())?;
        Ok(())
    }
}

impl Acquisition {
    /// Exports a clip, fetching whatever its cut lacks from the origin (FR-E13).
    pub async fn export(
        &self,
        library: &Library,
        tools: &Ffmpeg,
        target: &ExportTarget,
        destination: Option<&Destination>,
        zone: Tz,
        progress: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<ExportReport, AcquireError> {
        export_with(
            library,
            tools,
            target,
            destination,
            zone,
            &Fetching(self, library),
            progress,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dalsegno_store::streams::NewStream;
    use serde_json::Value;
    use tempfile::tempdir;

    fn library_with_clip() -> (tempfile::TempDir, Library, i64) {
        let root = tempdir().unwrap();
        let library = Library::open(&root.path().join("data")).unwrap();
        let clip = {
            let database = lock(&library.database).unwrap();
            database
                .insert_stream(&NewStream {
                    video_id: "abcDEF123_-".to_string(),
                    title: "Example TV".to_string(),
                    channel_id: None,
                    channel_name: None,
                    thumbnail_url: None,
                    video_itag: Some(248),
                    audio_itag: 140,
                    fragment_len: 5.0,
                    registered_at: 0,
                })
                .unwrap();
            database
                .connection()
                .execute(
                    "INSERT INTO clips (state, kind, stream_id, start_time, end_time, name)
                     VALUES ('draft', 'addition', 1, 10.0, 70.0, 'Example TV 20261211 Added')",
                    [],
                )
                .unwrap();
            database.connection().last_insert_rowid()
        };
        (root, library, clip)
    }

    fn posts(library: &Library) -> Vec<(String, String, Value)> {
        lock(&library.database)
            .unwrap()
            .pending_notifications(10)
            .unwrap()
            .into_iter()
            .map(|post| {
                let body = serde_json::from_str(&post.body).unwrap();
                (post.kind, post.subject, body)
            })
            .collect()
    }

    #[test]
    fn a_finished_export_posts_where_the_clip_went() {
        let (_root, library, clip) = library_with_clip();
        let report = ExportReport {
            clip,
            built: None,
            published: Some(PublishReport {
                target: PathBuf::from("/library/Example TV/Example TV 20261211 Added"),
                already_there: false,
                plex: None,
            }),
        };

        library.post_export(42, clip, Ok(&report)).unwrap();

        let posted = posts(&library);
        assert_eq!(posted.len(), 1);
        let (kind, subject, body) = &posted[0];
        assert_eq!(
            (kind.as_str(), subject.as_str()),
            ("export", "clip:1:exported:42")
        );
        assert_eq!(body["stream"], "Example TV");
        assert_eq!(body["name"], "Example TV 20261211 Added");
        assert_eq!(
            body["folder"],
            "/library/Example TV/Example TV 20261211 Added"
        );
    }

    #[test]
    fn a_failed_export_posts_why_and_each_job_posts_once() {
        let (_root, library, clip) = library_with_clip();

        library
            .post_export(42, clip, Err("the origin refused"))
            .unwrap();
        library
            .post_export(42, clip, Err("the origin refused"))
            .unwrap();
        library
            .post_export(43, clip, Err("the origin refused"))
            .unwrap();

        let subjects: Vec<String> = posts(&library).into_iter().map(|post| post.1).collect();
        assert_eq!(subjects, ["clip:1:failed:42", "clip:1:failed:43"]);
    }
}
