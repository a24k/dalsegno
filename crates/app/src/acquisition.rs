//! The use cases the CLI calls in process, and the API will wrap at milestone 5 (D-17).
//!
//! Text input is validated here, before any external call.

use crate::backfill::{BackfillReport, Progress, backfill};
use crate::doctor::{DoctorReport, run_doctor};
use crate::error::AcquireError;
use crate::export::DiskSpace;
use crate::family::{FamilyController, SharedFamily};
use crate::features::{FeatureReport, extract_features};
use crate::fetch::{
    FetchLimits, FetchRange, FetchReport, Fetcher, Ledger, RetryPolicy, SharedDatabase,
    fetch_range, lock,
};
use crate::follow::{FollowEnd, FollowPolicy, follow};
use crate::monitor::{MonitorReport, run_pass};
use crate::probe::{ProbeReport, ProbeTools, probe_stream};
use crate::retention::{SweepReport, sweep};
use crate::schedule::{Priority, Requests, Scheduler};
use crate::session::{Clock, Session, system_clock};
pub use dalsegno_core::stream::IpPolicy;

use dalsegno_core::stream::VideoId;
use dalsegno_io::fragments::FragmentStore;
use dalsegno_io::http::{BindAddresses, FragmentClient};
use dalsegno_io::tools::{find_program, has_ipv6_route};
use dalsegno_io::ytdlp::YtDlp;
use dalsegno_store::database::Database;
use dalsegno_store::streams::{NewStream, StreamRow};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tokio::task::spawn_blocking;

const YT_DLP: &str = "yt-dlp";
const DATABASE_FILE: &str = "dalsegno.sqlite3";
/// Local files of exports in progress, under the data directory.
const WORK_DIRECTORY: &str = "work";
const MILLIS_PER_SECOND: i64 = 1_000;

/// Settings shared by the acquisition use cases.
#[derive(Debug, Clone, PartialEq)]
pub struct AcquisitionOptions {
    /// IP family policy.
    pub policy: IpPolicy,
    /// Cookie file for yt-dlp.
    pub cookies: Option<PathBuf>,
    /// The request budget, shared by every stream and job.
    pub limits: FetchLimits,
}

/// The database and fragment files under one data directory.
#[derive(Debug, Clone)]
pub struct Library {
    pub(crate) database: SharedDatabase,
    pub(crate) store: FragmentStore,
    pub(crate) work: PathBuf,
    pub(crate) disk: DiskSpace,
}

impl Library {
    /// Runs one pass of analysis over a stream.
    pub async fn analyse(&self, stream: &str) -> Result<MonitorReport, AcquireError> {
        let row = self.registered(stream)?;
        let database = Arc::clone(&self.database);
        let now = system_clock()() as i64 * MILLIS_PER_SECOND;
        spawn_blocking(move || run_pass(&database, &row, now))
            .await
            .map_err(|_| AcquireError::Task)?
    }

    /// Returns the database, for the service's own work.
    pub fn database(&self) -> SharedDatabase {
        Arc::clone(&self.database)
    }

    /// Opens or creates the library.
    pub fn open(data_dir: &Path) -> Result<Self, AcquireError> {
        // SQLite would only say it cannot open its file, so the directory is tried first.
        fs::create_dir_all(data_dir)
            .and_then(|()| tempfile::tempfile_in(data_dir))
            .map_err(|source| AcquireError::DataDirectory {
                path: data_dir.to_path_buf(),
                source,
            })?;
        let database = Database::open(&data_dir.join(DATABASE_FILE))?;
        let schema = database.schema();
        if schema.found == schema.now {
            tracing::info!(schema = schema.now, "database ready");
        } else {
            tracing::info!(from = schema.found, to = schema.now, "database migrated");
        }
        Ok(Self {
            database: Arc::new(Mutex::new(database)),
            store: FragmentStore::new(data_dir),
            work: data_dir.join(WORK_DIRECTORY),
            disk: DiskSpace::default(),
        })
    }

    pub(crate) fn registered(&self, input: &str) -> Result<StreamRow, AcquireError> {
        let video = parse_stream(input)?;
        lock(&self.database)?
            .stream_by_video_id(video.as_str())?
            .ok_or_else(|| AcquireError::NotRegistered(video.to_string()))
    }

    /// Brings a stream's envelope up to date.
    pub async fn features(&self, stream: &str) -> Result<FeatureReport, AcquireError> {
        let row = self.registered(stream)?;
        let library = self.clone();
        spawn_blocking(move || {
            let mut database = lock(&library.database)?;
            extract_features(&mut database, &library.store, &row)
        })
        .await
        .map_err(|_| AcquireError::Task)?
    }

    /// Removes what retention allows.
    pub async fn sweep(&self) -> Result<SweepReport, AcquireError> {
        let library = self.clone();
        let now = system_clock()() as i64 * MILLIS_PER_SECOND;
        spawn_blocking(move || sweep(&mut *lock(&library.database)?, &library.store, now))
            .await
            .map_err(|_| AcquireError::Task)?
    }
}

/// One range to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    /// Video ID or URL.
    pub stream: String,
    /// Format.
    pub itag: u32,
    /// First `sq`.
    pub first: u64,
    /// Last `sq`.
    pub last: u64,
    /// Where to join the range, once it is complete.
    pub output: Option<PathBuf>,
}

/// What registering a stream produced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AddReport {
    /// Row ID of the stream.
    pub stream_id: i64,
    /// What the probe learned.
    pub probe: ProbeReport,
}

/// The acquisition use cases, wired to the real adapters.
#[derive(Debug, Clone)]
pub struct Acquisition {
    resolver: Arc<YtDlp>,
    /// Every request of every use case, within one budget (FR-A8).
    requests: Requests,
    family: SharedFamily,
    has_ipv6: bool,
}

impl Acquisition {
    /// Detects the IPv6 route and builds the adapters.
    pub fn new(options: AcquisitionOptions) -> Result<Self, AcquireError> {
        options.limits.validate()?;
        let has_ipv6 = has_ipv6_route();
        let program = find_program(YT_DLP).unwrap_or_else(|| PathBuf::from(YT_DLP));
        let client = FragmentClient::new(BindAddresses::default())?;
        Ok(Self {
            resolver: Arc::new(YtDlp::new(program, options.cookies)),
            requests: Requests::new(client, Scheduler::new(options.limits), Priority::Prefetch),
            family: FamilyController::new(options.policy, has_ipv6).shared(),
            has_ipv6,
        })
    }

    /// The request budget every stream and job shares.
    pub fn limits(&self) -> FetchLimits {
        self.requests.limits()
    }

    /// Changes the shared request budget for the requests that start from now on, checked as
    /// it is at start (D-24).
    pub fn set_limits(&self, limits: FetchLimits) -> Result<(), AcquireError> {
        limits.validate()?;
        self.requests.set_limits(limits);
        Ok(())
    }

    /// Reports tools, routes and the family state, with URL resolution if a stream is given.
    pub async fn doctor(&self, stream: Option<&str>) -> Result<DoctorReport, AcquireError> {
        let video = stream.map(parse_stream).transpose()?;
        let family = self.family.lock().await.clone();
        Ok(run_doctor(
            self.resolver.as_ref(),
            &family,
            self.has_ipv6,
            self.requests.limits(),
            video.as_ref(),
        )
        .await)
    }

    /// Reads a stream's metadata and checks its formats.
    pub async fn probe(&self, stream: &str) -> Result<ProbeReport, AcquireError> {
        let video = parse_stream(stream)?;
        let tools = ProbeTools {
            ffprobe: require_program("ffprobe")?,
            ffmpeg: require_program("ffmpeg")?,
        };
        let clock = system_clock();
        probe_stream(
            self.resolver.as_ref(),
            &self.requests.at(Priority::Prefetch),
            &tools,
            &video,
            &self.family,
            &clock,
        )
        .await
    }

    /// Probes a stream and stores it in the `registered` state (FR-S1, FR-S2).
    pub async fn add(&self, library: &Library, stream: &str) -> Result<AddReport, AcquireError> {
        let video = parse_stream(stream)?;
        let probe = self.probe(stream).await?;
        let no_audio = || AcquireError::NoAudio(probe.why_no_audio());
        let audio = probe.audio.as_ref().ok_or_else(no_audio)?;
        let fragment_len = probe.fragment_seconds.ok_or_else(no_audio)?;
        let row = NewStream {
            video_id: video.to_string(),
            title: probe.title.clone(),
            channel_id: probe.channel_id.clone(),
            channel_name: probe.channel.clone(),
            thumbnail_url: probe.thumbnail.clone(),
            video_itag: probe.video.as_ref().map(|format| format.itag),
            audio_itag: audio.itag,
            fragment_len,
            registered_at: system_clock()() as i64 * MILLIS_PER_SECOND,
        };
        let stream_id = lock(&library.database)?.insert_stream(&row)?;
        Ok(AddReport { stream_id, probe })
    }

    /// Fetches a range, and joins it when it is complete and an output is set.
    pub async fn fetch(
        &self,
        library: &Library,
        request: FetchRequest,
    ) -> Result<FetchReport, AcquireError> {
        let row = library.registered(&request.stream)?;
        let fetcher = Arc::new(self.fetcher(library, &row, request.itag, Priority::Prefetch)?);
        let range = FetchRange {
            stream_id: row.id,
            itag: request.itag,
            first: request.first,
            last: request.last,
        };
        let report = fetch_range(fetcher, range).await?;
        if let Some(output) = request.output.filter(|_| report.is_complete()) {
            let store = library.store.clone();
            let (id, itag, first, last) = (row.id, request.itag, request.first, request.last);
            spawn_blocking(move || store.concat(id, itag, first, last, &output))
                .await
                .map_err(|_| AcquireError::Task)??;
        }
        Ok(report)
    }

    /// Fills the last `hours` of a stream's audio, telling `progress` how far it has come.
    pub async fn backfill(
        &self,
        library: &Library,
        stream: &str,
        hours: f64,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Result<BackfillReport, AcquireError> {
        let row = library.registered(stream)?;
        let fetcher = self.fetcher(library, &row, row.stream.audio_itag, Priority::Backfill)?;
        backfill(Arc::new(fetcher), row.stream.fragment_len, hours, progress).await
    }

    /// Follows a stream's audio until `stop` turns true, the stream ends, or following fails.
    pub async fn follow(
        &self,
        library: &Library,
        row: &StreamRow,
        stop: watch::Receiver<bool>,
    ) -> Result<FollowEnd, AcquireError> {
        let fetcher = self.fetcher(library, row, row.stream.audio_itag, Priority::Follow)?;
        let policy = FollowPolicy::for_fragment_length(row.stream.fragment_len);
        match follow(Arc::new(fetcher), policy, stop).await {
            Err(error @ AcquireError::FamilyExhausted(_)) => {
                Ok(FollowEnd::Refused(error.to_string()))
            }
            other => other,
        }
    }

    pub(crate) fn fetcher(
        &self,
        library: &Library,
        row: &StreamRow,
        itag: u32,
        priority: Priority,
    ) -> Result<Fetcher<YtDlp>, AcquireError> {
        let video = parse_stream(&row.stream.video_id)?;
        let clock: Clock = system_clock();
        Ok(Fetcher {
            session: Session::new(
                Arc::clone(&self.resolver),
                video,
                itag,
                Arc::clone(&self.family),
                Arc::clone(&clock),
                RetryPolicy::default().base_delay,
            ),
            requests: self.requests.at(priority),
            store: library.store.clone(),
            retry: RetryPolicy::default(),
            ledger: Ledger {
                database: Arc::clone(&library.database),
                stream_id: row.id,
                itag,
                fragment_len: row.stream.fragment_len,
            },
            clock,
        })
    }
}

/// Returns the video ID of an ID or URL.
pub fn video_id_of(input: &str) -> Result<String, AcquireError> {
    Ok(parse_stream(input)?.to_string())
}

fn parse_stream(input: &str) -> Result<VideoId, AcquireError> {
    VideoId::parse(input).map_err(|_| AcquireError::InvalidRequest("not a video ID or video URL"))
}

fn require_program(name: &'static str) -> Result<PathBuf, AcquireError> {
    find_program(name).ok_or(AcquireError::InvalidRequest(
        "ffprobe and ffmpeg must be installed",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acquisition() -> Acquisition {
        Acquisition::new(AcquisitionOptions {
            policy: IpPolicy::V4Only,
            cookies: None,
            limits: FetchLimits::default(),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn bad_stream_ids_are_rejected_before_any_external_call() {
        let tool = acquisition();
        let request = FetchRequest {
            stream: "--exec=rm".to_string(),
            itag: 140,
            first: 1,
            last: 1,
            output: None,
        };
        let data = tempfile::tempdir().unwrap();
        let library = Library::open(data.path()).unwrap();

        assert!(matches!(
            tool.fetch(&library, request).await,
            Err(AcquireError::InvalidRequest(_))
        ));
        assert!(matches!(
            tool.probe("--exec=rm").await,
            Err(AcquireError::InvalidRequest(_))
        ));
        assert!(matches!(
            tool.doctor(Some("--exec=rm")).await,
            Err(AcquireError::InvalidRequest(_))
        ));
    }

    #[tokio::test]
    async fn streams_must_be_registered_before_use() {
        let data = tempfile::tempdir().unwrap();
        let library = Library::open(data.path()).unwrap();

        assert!(matches!(
            library.features("abcDEF123_-").await,
            Err(AcquireError::NotRegistered(_))
        ));
        assert!(matches!(
            acquisition()
                .backfill(&library, "abcDEF123_-", 1.0, &|_| {})
                .await,
            Err(AcquireError::NotRegistered(_))
        ));
    }

    #[tokio::test]
    async fn sweeping_an_empty_library_does_nothing() {
        let data = tempfile::tempdir().unwrap();

        let report = Library::open(data.path()).unwrap().sweep().await.unwrap();

        assert_eq!(report, SweepReport::default());
    }

    /// Runs `check` with `directory` read-only, then makes it writable again for cleanup.
    #[cfg(unix)]
    fn read_only(directory: &Path, check: impl FnOnce()) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o555)).unwrap();
        check();
        fs::set_permissions(directory, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_data_directory_that_cannot_be_written_is_named() {
        let data = tempfile::tempdir().unwrap();

        read_only(data.path(), || {
            let error = Library::open(data.path()).unwrap_err();

            assert!(
                matches!(error, AcquireError::DataDirectory { .. }),
                "{error}"
            );
            let message = error.to_string();
            assert!(
                message.contains(&data.path().display().to_string()),
                "{message}"
            );
            assert!(message.contains("not writable"), "{message}");
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_data_directory_that_cannot_be_created_is_named() {
        let parent = tempfile::tempdir().unwrap();
        let data = parent.path().join("data");

        read_only(parent.path(), || {
            let error = Library::open(&data).unwrap_err();

            assert!(
                matches!(error, AcquireError::DataDirectory { .. }),
                "{error}"
            );
            assert!(
                error.to_string().contains(&data.display().to_string()),
                "{error}"
            );
        });
    }

    #[test]
    fn limits_that_would_stop_every_request_are_rejected_at_start() {
        let options = AcquisitionOptions {
            policy: IpPolicy::V4Only,
            cookies: None,
            limits: FetchLimits {
                concurrency: 0,
                requests_per_second: 4.0,
            },
        };

        assert!(matches!(
            Acquisition::new(options),
            Err(AcquireError::InvalidRequest(_))
        ));
    }

    #[test]
    fn new_limits_are_checked_before_they_apply() {
        let acquisition = acquisition();
        let before = acquisition.limits();
        let stalled = FetchLimits {
            concurrency: 0,
            ..before
        };
        let slower = FetchLimits {
            requests_per_second: 1.0,
            ..before
        };

        assert!(acquisition.set_limits(stalled).is_err());
        assert_eq!(acquisition.limits(), before);
        acquisition.set_limits(slower).unwrap();
        assert_eq!(acquisition.limits(), slower);
    }

    #[tokio::test]
    async fn doctor_works_without_a_stream() {
        let report = acquisition().doctor(None).await.unwrap();

        assert_eq!(report.policy, IpPolicy::V4Only);
        assert!(report.resolution.is_empty());
    }
}
