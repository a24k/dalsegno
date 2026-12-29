//! Making the finished folder of a cut (FR-E4 to FR-E9, FR-E12). Streams are copied, never
//! encoded (G4).

use super::MAX_CLIP_SECONDS;
use crate::acquisition::Library;
use crate::error::AcquireError;
use crate::fetch::lock;
use crate::zone::{abbreviation, local_time};
use chrono_tz::Tz;
use dalsegno_core::export::{
    ExportKind, ExportName, FragmentRange, LocalTime, NameParts, NfoParts, Piece, check_air_time,
    given_name, plan_cut, render_name, render_nfo, sanitise_info,
};
use dalsegno_io::ffmpeg::{Assembly, Ffmpeg, MediaFacts, Tags};
use dalsegno_store::clips::ClipRow;
use dalsegno_store::fragments::FragmentRow;
use dalsegno_store::programs::ProgramRow;
use dalsegno_store::streams::StreamRow;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::task::spawn_blocking;

/// A poster sits this far into an addition by default, past any title card.
const DEFAULT_POSTER_SECONDS: f64 = 90.0;
/// Fragments past the expected end, as fragments are not all one length. They are fetched only
/// when the cut needs them, as they may not exist yet.
pub(crate) const SPARE_FRAGMENTS: u64 = 2;
/// Thumbnails come from here. Anything else in a stored URL is not followed.
const THUMBNAIL_HOST_SUFFIX: &str = ".ytimg.com";

/// The time a version was on air, in stream time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirTime {
    /// When it began.
    pub from: f64,
    /// When it was superseded, if it was.
    pub until: Option<f64>,
}

/// Tags that replace the proposed ones (FR-E8).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagEdits {
    /// `artist`.
    pub artist: Option<String>,
    /// `date`.
    pub date: Option<String>,
    /// `description`.
    pub description: Option<String>,
}

/// One cut, worked out from a draft clip.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CutRequest {
    /// What it holds.
    pub kind: ExportKind,
    /// Length, in seconds. The end can be any frame.
    pub duration: f64,
    /// The period a cycle should last, in seconds; none for an addition.
    pub period: Option<f64>,
    /// The moment the name refers to, in Unix seconds.
    pub named_at: i64,
    /// The time zone of the name, the date and the description.
    pub zone: Tz,
    /// Checked for a full cycle (FR-E5).
    pub air_time: Option<AirTime>,
    /// Goes ahead with a cycle outside its air time, or with no air time given.
    pub override_air_time: bool,
    /// Goes ahead with a cycle that is not one period long.
    pub accept_length: bool,
    /// Replacements for the proposed tags.
    pub tags: TagEdits,
    /// Where a poster frame sits in an addition, in seconds from its start.
    pub poster_seconds: Option<f64>,
    /// A name a person gave instead of the rendered one.
    pub name: Option<String>,
}

/// What a cut produced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CutReport {
    /// Row ID of the clip.
    pub clip_id: i64,
    /// Output name.
    pub name: String,
    /// Finished folder in the work area.
    pub folder: PathBuf,
    /// Fragments used.
    pub range: FragmentRange,
    /// Length of the mp4, as ffprobe reads it.
    pub duration: f64,
}

fn pieces(rows: &[FragmentRow]) -> Vec<Piece> {
    rows.iter()
        .map(|row| Piece {
            sq: row.sq,
            time: row.stream_time,
            duration: row.duration,
        })
        .collect()
}

/// A length as `m:ss`, or `h:mm:ss` from an hour on.
fn length_text(seconds: f64) -> String {
    let whole = seconds.round() as u64;
    let (hours, minutes, rest) = (whole / 3_600, whole % 3_600 / 60, whole % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{rest:02}")
    } else {
        format!("{minutes}:{rest:02}")
    }
}

/// Proposes the tags of a cut (FR-E8), which `edits` override.
fn proposed_tags(
    name: &ExportName,
    request: &CutRequest,
    program: &ProgramRow,
    row: &StreamRow,
) -> Tags {
    let program = &program.program;
    let named = local_time(request.named_at, request.zone);
    let length = length_text(request.duration);
    let description = match request.kind {
        ExportKind::Addition => format!("Only the part added to the loop, {length} long."),
        ExportKind::FirstCycle | ExportKind::Cycle => {
            program.description.clone().unwrap_or_else(|| {
                format!(
                    "The whole loop as it ran from {} {}, {length} long.",
                    named.iso_minute(),
                    abbreviation(request.named_at, request.zone)
                )
            })
        }
    };
    let edits = request.tags.clone();
    Tags {
        title: name.title.clone(),
        artist: edits
            .artist
            .or_else(|| program.artist.clone())
            .or_else(|| row.stream.channel_name.clone())
            .unwrap_or_default(),
        date: edits
            .date
            .or_else(|| program.content_date.clone())
            .unwrap_or_else(|| named.iso_date()),
        description: edits.description.unwrap_or(description),
        audio_language: program.audio_language.clone(),
    }
}

pub(crate) fn check_air(request: &CutRequest, start: f64, end: f64) -> Result<(), AcquireError> {
    if request.kind == ExportKind::Addition || request.override_air_time {
        return Ok(());
    }
    let air = request.air_time.ok_or(AcquireError::InvalidRequest(
        "a cycle needs its air time, or an override",
    ))?;
    Ok(check_air_time(start, end, air.from, air.until)?)
}

/// How far a cycle's length may differ from its period without being accepted, in seconds.
const LENGTH_TOLERANCE_SECONDS: f64 = 1.0;

pub(crate) fn check_length(request: &CutRequest) -> Result<(), AcquireError> {
    let Some(period) = request.period else {
        return Ok(());
    };
    let is_off = (request.duration - period).abs() > LENGTH_TOLERANCE_SECONDS;
    if request.kind == ExportKind::Addition || request.accept_length || !is_off {
        return Ok(());
    }
    Err(AcquireError::InvalidRequest(
        "a cycle that is not one period long needs accept_length",
    ))
}

/// The work area's directory for one clip: its joined files and its folder.
pub(super) fn clip_directory(library: &Library, clip_id: i64) -> PathBuf {
    library.work.join(format!("clip-{clip_id}"))
}

pub(crate) fn expected_fragments(request: &CutRequest, row: &StreamRow) -> u64 {
    ((request.duration / row.stream.fragment_len).ceil() as u64).saturating_sub(1)
}

fn is_thumbnail(url: &str) -> bool {
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next());
    host.is_some_and(|host| {
        host.ends_with(THUMBNAIL_HOST_SUFFIX)
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    })
}

/// Whether a poster time lies inside a cut of `duration` seconds.
pub(crate) fn is_inside_cut(seconds: f64, duration: f64) -> bool {
    seconds.is_finite() && seconds >= 0.0 && seconds < duration
}

/// The poster's place: the one chosen, as chosen, or else the default kept inside a short
/// addition and rounded to a tenth of a second.
pub(crate) fn poster_seconds(request: &CutRequest) -> f64 {
    request
        .poster_seconds
        .filter(|seconds| is_inside_cut(*seconds, request.duration))
        .unwrap_or_else(|| {
            let middle = (request.duration / 2.0 * 10.0).floor() / 10.0;
            DEFAULT_POSTER_SECONDS.min(middle)
        })
}

/// Fails unless the mp4 is the cut that was asked for: length within one frame, both streams
/// there, and codecs unchanged.
fn verify(
    output: &MediaFacts,
    source_video: &MediaFacts,
    source_audio: &MediaFacts,
    duration: f64,
) -> Result<f64, AcquireError> {
    let found = output
        .duration
        .ok_or_else(|| AcquireError::Verification("no duration".to_string()))?;
    let frame = source_video
        .frame_rate
        .filter(|rate| *rate > 0.0)
        .map_or(0.05, |rate| 1.0 / rate);
    if (found - duration).abs() > frame {
        return Err(AcquireError::Verification(format!(
            "{found} s instead of {duration} s"
        )));
    }
    let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
    if !same(&output.video_codec, &source_video.video_codec) {
        return Err(AcquireError::Verification("the video changed".to_string()));
    }
    if !same(&output.audio_codec, &source_audio.audio_codec) {
        return Err(AcquireError::Verification("the audio changed".to_string()));
    }
    Ok(found)
}

/// Writes `info.json` from what is stored, through the allowlist. Nothing here came from a
/// delivery response, so no fragment URL can reach it.
fn info_json(row: &StreamRow, tags: &Tags) -> Result<String, AcquireError> {
    let stream = &row.stream;
    let info: Value = json!({
        "id": stream.video_id,
        "title": stream.title,
        "channel": stream.channel_name,
        "channel_id": stream.channel_id,
        "description": tags.description,
    });
    serde_json::to_string_pretty(&sanitise_info(&info))
        .map_err(|_| AcquireError::Verification("info.json".to_string()))
}

/// The steps of a cut once its fragments are stored.
pub(crate) struct Assembler<'a> {
    pub(crate) library: &'a Library,
    pub(crate) tools: &'a Ffmpeg,
    pub(crate) row: &'a StreamRow,
}

impl Assembler<'_> {
    /// Plans the cut from stored fragments, which must be there.
    pub(crate) fn plan(
        &self,
        clip: &ClipRow,
        request: &CutRequest,
    ) -> Result<FragmentRange, AcquireError> {
        let (first, last) = (clip.clip.sq_first, clip.clip.sq_last);
        let id = self.row.id;
        let (video, audio) = {
            let database = lock(&self.library.database)?;
            (
                database.fragments_in_range(id, clip.clip.video_itag, first, last)?,
                database.fragments_in_range(id, clip.clip.audio_itag, first, last)?,
            )
        };
        let (Some(video_first), Some(audio_first)) = (video.first(), audio.first()) else {
            return Err(AcquireError::InvalidRequest(
                "the cut's fragments are missing",
            ));
        };
        let start = video_first.stream_time;
        let video_range = plan_cut(&pieces(&video), start, request.duration)?;
        let audio_range = plan_cut(&pieces(&audio), audio_first.stream_time, request.duration)?;
        check_air(request, start, start + request.duration)?;
        Ok(FragmentRange {
            sq_first: video_range.sq_first,
            sq_last: video_range.sq_last.max(audio_range.sq_last),
        })
    }

    async fn poster(
        &self,
        video: &Path,
        folder: &Path,
        name: &str,
        at: Option<f64>,
    ) -> Result<(), AcquireError> {
        let path = folder.join(format!("{name}.jpg"));
        match (at, self.row.stream.thumbnail_url.as_deref()) {
            (Some(seconds), _) => self.tools.extract_frame(video, seconds, &path).await?,
            (None, Some(url)) if is_thumbnail(url) => {
                self.tools.fetch_thumbnail(url, &path).await?;
            }
            (None, _) => self.tools.extract_frame(video, 0.0, &path).await?,
        }
        fs::copy(&path, folder.join(format!("{name}-fanart.jpg")))?;
        Ok(())
    }

    /// Joins the fragments and writes the finished folder. `named_at` is the moment the name
    /// refers to.
    pub(crate) async fn build(
        &self,
        clip: &ClipRow,
        range: FragmentRange,
        tags: Tags,
        named_at: LocalTime,
        on_time: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<CutReport, AcquireError> {
        let name = clip.clip.name.clone();
        let directory = clip_directory(self.library, clip.id);
        let folder = directory.join(&name);
        let video = directory.join("video.webm");
        let audio = directory.join("audio.m4a");
        let store = self.library.store.clone();
        let (id, video_itag, audio_itag) =
            (self.row.id, clip.clip.video_itag, clip.clip.audio_itag);
        let (joined_video, joined_audio, target) = (video.clone(), audio.clone(), folder.clone());
        spawn_blocking(move || -> std::io::Result<()> {
            fs::create_dir_all(&target)?;
            store.concat(id, video_itag, range.sq_first, range.sq_last, &joined_video)?;
            store.concat(id, audio_itag, range.sq_first, range.sq_last, &joined_audio)
        })
        .await
        .map_err(|_| AcquireError::Task)??;
        let output = folder.join(format!("{name}.mp4"));
        let duration = clip.clip.duration;
        self.tools
            .assemble_with_progress(
                &Assembly {
                    video: video.clone(),
                    audio: audio.clone(),
                    duration: format!("{duration:.3}"),
                    tags: tags.clone(),
                    output: output.clone(),
                },
                on_time,
            )
            .await?;
        let found = verify(
            &self.tools.probe(&output).await?,
            &self.tools.probe(&video).await?,
            &self.tools.probe(&audio).await?,
            duration,
        )?;
        self.poster(&video, &folder, &name, clip.clip.poster_time)
            .await?;
        fs::write(
            folder.join(format!("{name}.info.json")),
            info_json(self.row, &tags)?,
        )?;
        let nfo = render_nfo(&NfoParts {
            title: &tags.title,
            description: &tags.description,
            artist: &tags.artist,
            named_at,
            duration: found,
            video_id: &self.row.stream.video_id,
            sq_first: range.sq_first,
        });
        fs::write(folder.join(format!("{name}.nfo")), nfo)?;
        fs::remove_file(&video)?;
        fs::remove_file(&audio)?;
        Ok(CutReport {
            clip_id: clip.id,
            name,
            folder,
            range,
            duration: found,
        })
    }
}

/// Renders the name, or checks the one given, and proposes tags.
pub(crate) fn prepare(
    request: &CutRequest,
    program: &ProgramRow,
    row: &StreamRow,
) -> Result<(ExportName, Tags), AcquireError> {
    if !(request.duration > 0.0 && request.duration <= MAX_CLIP_SECONDS) {
        return Err(AcquireError::InvalidRequest(
            "a cut's length is out of range",
        ));
    }
    let name = match request.name.as_deref() {
        Some(given) => given_name(given)?,
        None => render_name(&NameParts {
            template: &program.program.name_template,
            name: &program.program.short_name,
            suffix: &program.program.addition_suffix,
            kind: request.kind,
            at: local_time(request.named_at, request.zone),
        })?,
    };
    let tags = proposed_tags(&name, request, program, row);
    Ok((name, tags))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dalsegno_store::programs::NewProgram;
    use dalsegno_store::streams::NewStream;

    fn request(kind: ExportKind) -> CutRequest {
        CutRequest {
            kind,
            duration: 3_414.0,
            period: None,
            named_at: 1_793_372_160,
            zone: Tz::Asia__Tokyo,
            air_time: None,
            override_air_time: false,
            accept_length: false,
            tags: TagEdits::default(),
            poster_seconds: None,
            name: None,
        }
    }

    fn program() -> ProgramRow {
        ProgramRow {
            id: 1,
            program: NewProgram {
                short_name: "Example TV".to_string(),
                channel_id: None,
                name_template: "{name} {datetime}{suffix} ({year})".to_string(),
                addition_suffix: "追加分".to_string(),
                artist: None,
                content_date: Some("2026-01-01".to_string()),
                description: Some("One pass".to_string()),
                audio_language: None,
                output_dir: "Example TV".to_string(),
            },
        }
    }

    fn stream() -> StreamRow {
        StreamRow {
            id: 1,
            stream: NewStream {
                video_id: "AAAAAAAAAAA".to_string(),
                title: "Example".to_string(),
                channel_id: Some("UCexample".to_string()),
                channel_name: Some("The Channel".to_string()),
                thumbnail_url: None,
                video_itag: Some(248),
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            },
        }
    }

    fn facts(duration: Option<f64>, video: &str, audio: &str) -> MediaFacts {
        MediaFacts {
            duration,
            video_codec: Some(video.to_string()),
            audio_codec: Some(audio.to_string()),
            frame_rate: Some(30.0),
        }
    }

    #[test]
    fn an_addition_says_it_is_only_a_part() {
        let (name, tags) = prepare(&request(ExportKind::Addition), &program(), &stream()).unwrap();

        assert_eq!(name.title, tags.title);
        assert_eq!(
            tags.description,
            "Only the part added to the loop, 56:54 long."
        );
    }

    #[test]
    fn a_cycle_takes_the_programs_description() {
        let (_, tags) = prepare(&request(ExportKind::Cycle), &program(), &stream()).unwrap();

        assert_eq!(tags.description, "One pass");
    }

    #[test]
    fn a_cycle_without_a_program_description_says_what_it_holds() {
        let mut bare = program();
        bare.program.description = None;

        let (_, tags) = prepare(&request(ExportKind::Cycle), &bare, &stream()).unwrap();

        assert_eq!(
            tags.description,
            "The whole loop as it ran from 2026-10-30 23:56 JST, 56:54 long."
        );
    }

    #[test]
    fn the_name_the_date_and_the_description_follow_the_zone() {
        let mut bare = program();
        bare.program.description = None;
        bare.program.content_date = None;
        let elsewhere = CutRequest {
            named_at: 1_793_372_160 + 3_600,
            zone: Tz::Europe__Paris,
            ..request(ExportKind::Cycle)
        };

        let (name, tags) = prepare(&elsewhere, &bare, &stream()).unwrap();

        assert_eq!(name.name, "Example TV 20261030-1656 (2026)");
        assert_eq!(tags.date, "2026-10-30");
        assert_eq!(
            tags.description,
            "The whole loop as it ran from 2026-10-30 16:56 CET, 56:54 long."
        );
    }

    #[test]
    fn a_long_cut_gives_its_hours() {
        let mut bare = program();
        bare.program.description = None;
        let long = CutRequest {
            duration: 43_386.0,
            ..request(ExportKind::Cycle)
        };

        let (_, tags) = prepare(&long, &bare, &stream()).unwrap();

        assert!(
            tags.description.ends_with(", 12:03:06 long."),
            "{}",
            tags.description
        );
    }

    #[test]
    fn without_a_content_date_the_date_is_the_names() {
        let mut bare = program();
        bare.program.content_date = None;

        let (_, tags) = prepare(&request(ExportKind::Addition), &bare, &stream()).unwrap();

        assert_eq!(tags.date, "2026-10-30");
    }

    #[test]
    fn the_artist_falls_back_to_the_channel() {
        let (_, tags) = prepare(&request(ExportKind::Cycle), &program(), &stream()).unwrap();

        assert_eq!(tags.artist, "The Channel");
        assert_eq!(tags.date, "2026-01-01");
    }

    #[test]
    fn edits_win_over_proposals() {
        let edited = CutRequest {
            tags: TagEdits {
                artist: Some("Someone".to_string()),
                date: Some("2026-02-02".to_string()),
                description: Some("Mine".to_string()),
            },
            ..request(ExportKind::Cycle)
        };

        let (_, tags) = prepare(&edited, &program(), &stream()).unwrap();

        assert_eq!(tags.artist, "Someone");
        assert_eq!(tags.date, "2026-02-02");
        assert_eq!(tags.description, "Mine");
    }

    #[test]
    fn a_given_name_replaces_the_rendered_one() {
        let named = CutRequest {
            name: Some("My cut (2026)".to_string()),
            ..request(ExportKind::Addition)
        };

        let (name, tags) = prepare(&named, &program(), &stream()).unwrap();

        assert_eq!(
            (name.name.as_str(), tags.title.as_str()),
            ("My cut (2026)", "My cut")
        );
    }

    #[test]
    fn a_cut_with_no_length_is_refused() {
        for duration in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e12] {
            let bad = CutRequest {
                duration,
                ..request(ExportKind::Addition)
            };

            assert!(prepare(&bad, &program(), &stream()).is_err());
        }
    }

    #[test]
    fn only_thumbnail_hosts_are_read() {
        assert!(is_thumbnail("https://i.ytimg.com/vi/x/maxresdefault.jpg"));
        assert!(is_thumbnail("https://i9.ytimg.com/vi/x/a.webp"));
        assert!(!is_thumbnail("http://i.ytimg.com/vi/x/a.jpg"));
        assert!(!is_thumbnail("https://ytimg.com.example.invalid/a.jpg"));
        assert!(!is_thumbnail("https://192.168.0.1/a.jpg"));
        assert!(!is_thumbnail("https://i.ytimg.com@192.168.0.1/a.jpg"));
    }

    #[test]
    fn a_cycle_outside_its_air_time_is_blocked_until_overridden() {
        let cycle = CutRequest {
            air_time: Some(AirTime {
                from: 100.0,
                until: Some(200.0),
            }),
            ..request(ExportKind::Cycle)
        };

        assert!(check_air(&cycle, 50.0, 150.0).is_err());
        assert!(check_air(&cycle, 110.0, 150.0).is_ok());
        let forced = CutRequest {
            override_air_time: true,
            ..cycle
        };
        assert!(check_air(&forced, 50.0, 150.0).is_ok());
    }

    #[test]
    fn a_cycle_with_no_air_time_needs_an_override() {
        assert!(check_air(&request(ExportKind::Cycle), 0.0, 1.0).is_err());
    }

    #[test]
    fn a_cycle_off_its_period_is_blocked_until_accepted() {
        let cycle = CutRequest {
            period: Some(3_384.0),
            ..request(ExportKind::Cycle)
        };

        assert!(check_length(&cycle).is_err());
        let accepted = CutRequest {
            accept_length: true,
            ..cycle
        };
        assert!(check_length(&accepted).is_ok());
    }

    #[test]
    fn a_cycle_within_a_second_of_its_period_passes() {
        let cycle = CutRequest {
            period: Some(3_413.2),
            ..request(ExportKind::FirstCycle)
        };

        assert!(check_length(&cycle).is_ok());
    }

    #[test]
    fn an_addition_has_no_length_to_check() {
        let addition = CutRequest {
            period: Some(10.0),
            ..request(ExportKind::Addition)
        };

        assert!(check_length(&addition).is_ok());
    }

    #[test]
    fn a_cycle_with_no_period_passes_the_length_check() {
        assert!(check_length(&request(ExportKind::Cycle)).is_ok());
    }

    #[test]
    fn an_addition_has_no_air_time_to_check() {
        assert!(check_air(&request(ExportKind::Addition), 0.0, 1.0).is_ok());
    }

    #[test]
    fn a_poster_stays_inside_a_short_addition() {
        let short = CutRequest {
            duration: 100.0,
            ..request(ExportKind::Addition)
        };

        let uneven = CutRequest {
            duration: 25.008_041_999,
            ..request(ExportKind::Addition)
        };

        let chosen = CutRequest {
            poster_seconds: Some(70.0),
            ..short.clone()
        };

        assert_eq!(poster_seconds(&request(ExportKind::Addition)), 90.0);
        assert_eq!(poster_seconds(&short), 50.0);
        assert_eq!(poster_seconds(&uneven), 12.5);
        assert_eq!(poster_seconds(&chosen), 70.0, "a chosen frame is kept");
    }

    #[test]
    fn a_length_within_a_frame_passes() {
        let video = facts(None, "vp9", "");
        let audio = facts(None, "", "aac");

        let found = verify(&facts(Some(10.02), "vp9", "aac"), &video, &audio, 10.0);

        assert_eq!(found.unwrap(), 10.02);
    }

    #[test]
    fn a_length_off_by_more_than_a_frame_fails() {
        let video = facts(None, "vp9", "");
        let audio = facts(None, "", "aac");

        assert!(verify(&facts(Some(10.5), "vp9", "aac"), &video, &audio, 10.0).is_err());
    }

    #[test]
    fn a_frame_rate_of_zero_keeps_the_length_check() {
        let video = MediaFacts {
            frame_rate: Some(0.0),
            ..facts(None, "vp9", "")
        };
        let audio = facts(None, "", "aac");

        assert!(verify(&facts(Some(10.5), "vp9", "aac"), &video, &audio, 10.0).is_err());
    }

    #[test]
    fn a_changed_codec_fails() {
        let video = facts(None, "vp9", "");
        let audio = facts(None, "", "aac");

        assert!(verify(&facts(Some(10.0), "h264", "aac"), &video, &audio, 10.0).is_err());
        assert!(verify(&facts(Some(10.0), "vp9", "opus"), &video, &audio, 10.0).is_err());
    }

    #[test]
    fn a_missing_stream_fails() {
        let video = facts(None, "vp9", "");
        let audio = facts(None, "", "aac");
        let silent = MediaFacts {
            audio_codec: None,
            ..facts(Some(10.0), "vp9", "")
        };

        assert!(verify(&silent, &video, &audio, 10.0).is_err());
    }

    #[test]
    fn info_json_holds_no_delivery_details() {
        let tags = Tags {
            title: String::new(),
            artist: String::new(),
            date: String::new(),
            description: "Mine".to_string(),
            audio_language: None,
        };

        let text = info_json(&stream(), &tags).unwrap();

        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["id"], "AAAAAAAAAAA");
        assert_eq!(value["description"], "Mine");
        assert!(value.get("formats").is_none());
        assert!(value.get("thumbnail").is_none());
    }
}
