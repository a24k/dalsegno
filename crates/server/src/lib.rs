//! HTTP API, scheduler, job runner and stream supervisors.

use api::{ApiState, Services, router};
use dalsegno_app::acquisition::{Acquisition, AcquisitionOptions, FetchRequest, IpPolicy, Library};
use dalsegno_app::backfill::DEFAULT_HOURS;
use dalsegno_app::config::Config;
use dalsegno_app::export::{
    CANDIDATES, CandidatesTarget, Destination, EXPORT, ExportTarget, find_tools,
};
use dalsegno_app::fetch::FetchLimits;
use dalsegno_app::lifecycle::{
    ANALYSIS, BACKFILL, FEATURES, FETCH, FetchTarget, PREFETCH, PrefetchTarget, StreamTarget,
};
use dalsegno_app::settings::{LiveSettings, Operational};
use dalsegno_io::webhook::Webhook;
use dalsegno_store::jobs::JobRow;
use dalsegno_store::streams::StreamRow;
use notifier::Notifier;
use runner::{JobFuture, JobHandler, JobRunner, record_fraction, record_progress};
use scheduler::{SWEEP, run_scheduler};
use std::sync::Arc;
use supervisor::{FollowFuture, Follower, Supervisor};
use tokio::net::TcpListener;
use tokio::signal;
use tokio::sync::watch;

pub mod api;
mod catalog;
mod changes;
mod editor;
pub mod events;
mod export;
mod known;
pub mod notifier;
mod operations;
pub mod runner;
pub mod scheduler;
pub mod supervisor;
mod ui;

/// The real adapters behind the jobs and the follow tasks.
#[derive(Debug, Clone)]
struct Service {
    acquisition: Acquisition,
    library: Library,
    destination: Option<Destination>,
    settings: LiveSettings,
}

impl Service {
    async fn run_job(self, job: JobRow) -> Result<(), String> {
        let kind = job.job.kind.as_str();
        if kind == SWEEP {
            return self.sweep(job.id).await;
        }
        let invalid = || format!("the target of job {} is not valid", job.id);
        if kind == FETCH {
            let target = FetchTarget::parse(&job.job.target).ok_or_else(invalid)?;
            return self.fetch(target).await;
        }
        if kind == PREFETCH {
            let target = PrefetchTarget::parse(&job.job.target).ok_or_else(invalid)?;
            let done = self.acquisition.prefetch(&self.library, &target).await;
            return done.map_err(|error| error.to_string());
        }
        if kind == CANDIDATES {
            let target = CandidatesTarget::parse(&job.job.target).ok_or_else(invalid)?;
            let tools = find_tools().map_err(|error| error.to_string())?;
            let done = self
                .acquisition
                .prepare_editor(&self.library, &tools, target.clip)
                .await;
            return done.map_err(|error| error.to_string());
        }
        if kind == EXPORT {
            let target = ExportTarget::parse(&job.job.target).ok_or_else(invalid)?;
            return self.export(job.id, target).await;
        }
        let target = StreamTarget::parse(&job.job.target).ok_or_else(invalid)?;
        let stream = target.stream.as_str();
        let done = match kind {
            BACKFILL => {
                let database = self.library.database();
                let progress = |progress| record_progress(&database, job.id, progress);
                let hours = target.hours.unwrap_or(DEFAULT_HOURS);
                self.acquisition
                    .backfill(&self.library, stream, hours, &progress)
                    .await
                    .map(drop)
            }
            FEATURES => self.library.features(stream).await.map(drop),
            ANALYSIS => self.library.analyse(stream).await.map(drop),
            other => return Err(format!("unknown job kind {other}")),
        };
        done.map_err(|error| error.to_string())
    }
}

impl Service {
    /// Sweeps, and posts at once when that failed.
    async fn sweep(&self, job: i64) -> Result<(), String> {
        let done = self.library.sweep().await;
        done.map(drop).map_err(|error| {
            let why = error.to_string();
            if let Err(error) = self.library.post_failed_sweep(job, &why) {
                tracing::warn!(job, %error, "the failed sweep's post was not queued");
            }
            why
        })
    }

    /// Exports a clip, recording how far it has come on the job, and posts how it ended.
    async fn export(&self, job: i64, target: ExportTarget) -> Result<(), String> {
        let tools = find_tools().map_err(|error| error.to_string())?;
        let database = self.library.database();
        let progress = move |fraction| record_fraction(&database, job, fraction);
        let done = self
            .acquisition
            .export(
                &self.library,
                &tools,
                &target,
                self.destination.as_ref(),
                self.settings.current().timezone,
                &progress,
            )
            .await
            .map_err(|error| error.to_string());
        let outcome = done.as_ref().map_err(String::as_str);
        if let Err(error) = self.library.post_export(job, target.clip, outcome) {
            tracing::warn!(job, clip = target.clip, %error, "the export's post was not queued");
        }
        done.map(drop)
    }

    /// Fetches a range into the library, as `dalsegno fetch` asked, and fails unless all of
    /// it arrived.
    async fn fetch(&self, target: FetchTarget) -> Result<(), String> {
        let request = FetchRequest {
            stream: target.stream,
            itag: target.itag,
            first: target.first,
            last: target.last,
            output: None,
        };
        let report = self
            .acquisition
            .fetch(&self.library, request)
            .await
            .map_err(|error| error.to_string())?;
        if report.is_complete() {
            return Ok(());
        }
        Err(format!(
            "range incomplete: {} lost, {} failed",
            report.lost.len(),
            report.failed.len()
        ))
    }
}

/// Hands each change of the request budget to the shared scheduler until the service stops.
async fn apply_limits(
    mut settings: watch::Receiver<Operational>,
    acquisition: Acquisition,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            changed = settings.changed() => {
                if changed.is_err() {
                    break;
                }
                let limits = settings.borrow_and_update().limits;
                if let Err(error) = acquisition.set_limits(limits) {
                    tracing::warn!(error = %error, "the new request budget was not applied");
                }
            }
            _ = shutdown.wait_for(|is_stopping| *is_stopping) => break,
        }
    }
}

impl JobHandler for Service {
    fn run(&self, job: JobRow) -> JobFuture {
        Box::pin(self.clone().run_job(job))
    }
}

impl Follower for Service {
    fn follow(&self, row: StreamRow, stop: watch::Receiver<bool>) -> FollowFuture {
        let service = self.clone();
        Box::pin(async move {
            service
                .acquisition
                .follow(&service.library, &row, stop)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

async fn stopped(mut shutdown: watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|is_stopping| *is_stopping).await;
}

/// Runs the service until it is told to stop. Every stream and job shares `limits`.
pub async fn serve(config: &Config, policy: IpPolicy, limits: FetchLimits) -> anyhow::Result<()> {
    let library = Library::open(&config.data)?;
    let database = library.database();
    let acquisition = Acquisition::new(AcquisitionOptions {
        policy,
        cookies: config.cookies.clone(),
        limits,
    })?;
    let base = Operational {
        limits,
        daily_summary: config.daily_summary,
        timezone: config.timezone,
    };
    let (settings, left_off) = LiveSettings::load(base, database.clone())?;
    acquisition.set_limits(settings.current().limits)?;
    let ignored: Vec<String> = config
        .ignored
        .iter()
        .cloned()
        .chain(
            left_off
                .iter()
                .map(|key| format!("the stored {key} setting")),
        )
        .collect();
    let listener = TcpListener::bind(config.bind).await?;
    // The image binds every address inside its container and leaves the limit to the published
    // port, so this is a reminder at start rather than a warning on every run.
    if !config.bind.ip().is_loopback() {
        tracing::info!(
            bind = %config.bind,
            "the API has no login of its own, so anything beyond loopback needs an \
             authenticating proxy in front (D-20)"
        );
    }
    let services = Services {
        acquisition: acquisition.clone(),
        settings: settings.clone(),
        bootstrap: config.bootstrap_view(),
        destination: config.destination(),
    };
    let state = ApiState::new(library.clone(), config.public_url.as_deref(), services);
    let bus = state.events();
    let api = router(state);
    let service = Arc::new(Service {
        acquisition: acquisition.clone(),
        library,
        destination: config.destination(),
        settings: settings.clone(),
    });
    let runner = Arc::new(JobRunner::new(database.clone(), service.clone()));
    let requeued = runner.recover().map_err(anyhow::Error::msg)?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        requeued,
        "service starting"
    );
    for problem in &ignored {
        tracing::warn!(problem, "setting ignored");
    }
    if let Err(error) = notifier::announce_start(&database, requeued, &ignored) {
        tracing::warn!(error, "the start was not announced");
    }
    let (stop, shutdown) = watch::channel(false);
    let jobs = tokio::spawn(runner.run(shutdown.clone()));
    let schedule = tokio::spawn(run_scheduler(
        database.clone(),
        settings.subscribe(),
        shutdown.clone(),
    ));
    let budget = tokio::spawn(apply_limits(
        settings.subscribe(),
        acquisition,
        shutdown.clone(),
    ));
    let notices = config
        .webhook
        .clone()
        .map(|url| Webhook::new(url, config.webhook_format))
        .transpose()?
        .map(|hook| {
            let notifier = Notifier::new(
                database.clone(),
                Arc::new(hook),
                config.public_url.clone(),
                settings.subscribe(),
            );
            tokio::spawn(notifier.run(shutdown.clone()))
        });
    let updates = tokio::spawn(events::run_watcher(
        database.clone(),
        bus,
        events::POLL_INTERVAL,
        shutdown.clone(),
    ));
    let streams = tokio::spawn(Supervisor::new(database, service).run(shutdown.clone()));
    let http = tokio::spawn(
        axum::serve(listener, api)
            .with_graceful_shutdown(stopped(shutdown))
            .into_future(),
    );
    signal::ctrl_c().await?;
    tracing::info!("service stopping");
    stop.send(true)?;
    http.await??;
    updates.await?;
    streams.await?;
    jobs.await?;
    schedule.await?;
    budget.await?;
    if let Some(notices) = notices {
        notices.await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::tests::fixture;
    use dalsegno_app::fetch::lock;
    use dalsegno_store::jobs::{JobClass, NewJob};
    use dalsegno_store::notifications::Notification;

    /// Runs a sweep as a job, and returns how it ended and what is waiting to be posted.
    async fn swept(prepare: &str) -> (Result<(), String>, Vec<Notification>) {
        let fixture = fixture();
        let service = Service {
            acquisition: fixture.state.services.acquisition.clone(),
            library: fixture.state.library.clone(),
            destination: None,
            settings: fixture.state.services.settings.clone(),
        };
        let job = {
            let database = lock(&fixture.state.database).unwrap();
            let sweep = NewJob {
                kind: SWEEP.to_string(),
                class: JobClass::Cpu,
                target: "{}".to_string(),
            };
            let id = database.enqueue_job(&sweep, 0).unwrap();
            database.connection().execute_batch(prepare).unwrap();
            database.job(id).unwrap().unwrap()
        };
        let done = service.run_job(job).await;
        let database = lock(&fixture.state.database).unwrap();
        (done, database.pending_notifications(10).unwrap())
    }

    #[tokio::test]
    async fn a_sweep_that_fails_is_posted_at_once() {
        let (done, posts) = swept("DROP TABLE storage_samples; DROP TABLE sweeps;").await;

        let why = done.unwrap_err();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].subject, "sweep:1:failed");
        assert!(why.contains("sweeps"), "{why}");
    }

    #[tokio::test]
    async fn a_sweep_that_succeeds_posts_nothing() {
        let (done, posts) = swept("").await;

        assert_eq!((done, posts), (Ok(()), vec![]));
    }
}
