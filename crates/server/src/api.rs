//! The HTTP API. Web UI and CLI call the same endpoints (FR-C1).
//!
//! Handlers lock the database on a blocking thread, as a long feature run can hold it. Errors
//! carry a stable code, and internals stay in the logs.

use crate::catalog::{
    add_stream, create_program, link_stream, list_program_changes, list_programs, list_versions,
    patch_stream, program_detail, put_program, stream_storage, stream_storage_samples,
};
use crate::changes::{
    change_detail, change_diff, clip_detail, create_clip, dismiss_change, patch_clip,
};
use crate::editor::{clip_candidates, clip_preview, clip_sheet};
use crate::events::{CAPACITY, EventBus};
use crate::export::{get_export, get_poster, post_export};
use crate::known::{add_known_clip, list_known_clips, remove_known_clip};
use crate::operations::{create_job, doctor, get_settings, put_settings};
use crate::runner::now_ms;
use axum::extract::{Path, Query, Request, State};
use axum::http::uri::Authority;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use dalsegno_app::acquisition::{Acquisition, Library};
use dalsegno_app::error::AcquireError;
use dalsegno_app::export::Destination;
use dalsegno_app::exported::{Exported, exported};
use dalsegno_app::fetch::{SharedDatabase, lock};
use dalsegno_app::settings::LiveSettings;
use dalsegno_store::database::Database;
use dalsegno_store::jobs::{JobRow, JobState};
use dalsegno_store::status::{ChangeStatus, Listing, StreamStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore};
use tokio::task::spawn_blocking;

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 200;
/// Where a browser says the page that made a request is from.
const FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
/// Poster frames made at once. More wait, so a flood of requests cannot start as many ffmpeg.
const MAX_POSTERS: usize = 2;
/// What the Web UI and the CLI send with every call. A page of another site cannot add it
/// without a preflight, which this service never grants.
const CLIENT: HeaderName = HeaderName::from_static("x-dalsegno-client");

/// What the settings, diagnostics and job endpoints reach beyond the database.
#[derive(Debug, Clone)]
pub struct Services {
    /// Runs the diagnostics and holds the request budget.
    pub acquisition: Acquisition,
    /// The operational settings in force.
    pub settings: LiveSettings,
    /// The bootstrap values as the settings screen shows them.
    pub bootstrap: Value,
    /// Where exports go, when a library is set.
    pub destination: Option<Destination>,
}

/// What the handlers share.
#[derive(Debug, Clone)]
pub struct ApiState {
    pub(crate) library: Library,
    pub(crate) database: SharedDatabase,
    pub(crate) services: Services,
    /// The host of the public URL, which the proxy in front passes on.
    public_host: Option<String>,
    /// Live updates for the Web UI.
    events: EventBus,
    /// Held while the diagnostics try a stream, which runs yt-dlp several times.
    pub(crate) stream_check: Arc<Mutex<()>>,
    /// One permit for each poster frame being made.
    pub(crate) posters: Arc<Semaphore>,
}

impl ApiState {
    /// Makes the state. `public_url` is where the operator reaches the service, if anywhere
    /// beyond this machine.
    pub fn new(library: Library, public_url: Option<&str>, services: Services) -> Self {
        let database = library.database();
        let public_host = public_url
            .and_then(|url| url.parse::<Uri>().ok())
            .and_then(|uri| uri.host().map(str::to_ascii_lowercase));
        if public_url.is_some() && public_host.is_none() {
            tracing::warn!(
                "DALSEGNO_PUBLIC_URL has no host, such as https://dalsegno.example, so the API \
                 answers only to loopback and addresses"
            );
        }
        Self {
            library,
            database,
            public_host,
            events: EventBus::new(CAPACITY, services.settings.subscribe()),
            services,
            stream_check: Arc::default(),
            posters: Arc::new(Semaphore::new(MAX_POSTERS)),
        }
    }

    /// The bus the event stream reads, for the watcher that fills it.
    pub fn events(&self) -> EventBus {
        self.events.clone()
    }
}

#[derive(Debug, Serialize)]
struct Meta {
    total: u64,
    page: u32,
    limit: u32,
}

#[derive(Debug, Serialize)]
pub(crate) struct Envelope {
    success: bool,
    data: Value,
    error: Option<ErrorBody>,
    meta: Option<Meta>,
}

#[derive(Debug, Clone, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

/// A failed request, as the caller sees it.
#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    body: ErrorBody,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &'static str, message: &str) -> Self {
        Self {
            status,
            body: ErrorBody {
                code,
                message: message.to_string(),
            },
        }
    }

    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "no such item")
    }

    pub(crate) fn internal(detail: &str) -> Self {
        tracing::error!(detail, "request failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the request failed, see the service log",
        )
    }
}

impl From<AcquireError> for ApiError {
    fn from(error: AcquireError) -> Self {
        match error {
            AcquireError::InvalidRequest(message) => {
                Self::new(StatusCode::CONFLICT, "invalid_request", message)
            }
            error @ (AcquireError::NoSpace { .. } | AcquireError::SpaceRanOut { .. }) => {
                Self::new(StatusCode::CONFLICT, "no_space", &error.to_string())
            }
            AcquireError::NotFound(_) => Self::not_found(),
            AcquireError::NameTaken(name) => Self::new(
                StatusCode::CONFLICT,
                "name_taken",
                &format!("a clip named {name} already exists"),
            ),
            AcquireError::Name(error) => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_name",
                &format!("the name is not usable: {error}"),
            ),
            other => Self::internal(&other.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let envelope = Envelope {
            success: false,
            data: Value::Null,
            error: Some(self.body),
            meta: None,
        };
        (self.status, Json(envelope)).into_response()
    }
}

pub(crate) fn ok(data: Value) -> Json<Envelope> {
    Json(Envelope {
        success: true,
        data,
        error: None,
        meta: None,
    })
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct Paging {
    page: Option<u32>,
    limit: Option<u32>,
}

impl Paging {
    pub(crate) fn limit(self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }

    pub(crate) fn page(self) -> u32 {
        self.page.unwrap_or(1).max(1)
    }

    pub(crate) fn offset(self) -> u32 {
        (self.page() - 1).saturating_mul(self.limit())
    }

    pub(crate) fn envelope(self, total: u64, items: Vec<Value>) -> Json<Envelope> {
        Json(Envelope {
            success: true,
            data: Value::Array(items),
            error: None,
            meta: Some(Meta {
                total,
                page: self.page(),
                limit: self.limit(),
            }),
        })
    }
}

/// Runs a read or write on a blocking thread.
pub(crate) async fn with_database<T: Send + 'static>(
    database: &SharedDatabase,
    work: impl FnOnce(&Database) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let database = database.clone();
    spawn_blocking(move || {
        let guard = lock(&database).map_err(|error| ApiError::internal(&error.to_string()))?;
        work(&guard)
    })
    .await
    .map_err(|error| ApiError::internal(&error.to_string()))?
}

pub(crate) fn store_error(error: impl ToString) -> ApiError {
    ApiError::internal(&error.to_string())
}

/// Reads stored JSON, which is written by this program.
pub(crate) fn stored(text: Option<&str>) -> Value {
    text.and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null)
}

pub(crate) fn stream_json(stream: &StreamStatus) -> Value {
    json!({
        "id": stream.id,
        "video_id": stream.video_id,
        "title": stream.title,
        "state": stream.state.as_str(),
        "state_reason": stream.state_reason,
        "period": stream.period,
        "fragment_len": stream.fragment_len,
        "follow_sq": stream.follow_sq,
        "last_fetch_at": stream.last_fetch_at,
        "open_fragments": stream.open_fragments,
        "lost_fragments": stream.lost_fragments,
        "program_id": stream.program_id,
    })
}

/// Changes as the lists show them, with whether each is exported.
pub(crate) fn changes_json(
    database: &Database,
    changes: &[ChangeStatus],
) -> Result<Vec<Value>, AcquireError> {
    changes
        .iter()
        .map(|change| Ok(change_json(change, &exported(database, change)?)))
        .collect()
}

pub(crate) fn change_json(change: &ChangeStatus, exported: &Exported) -> Value {
    json!({
        "id": change.id,
        "program_id": change.program_id,
        "stream_id": change.stream_id,
        "state": change.state,
        "detected_at": change.detected_at,
        "dvr_deadline_at": change.dvr_deadline_at,
        "start_time": change.start_time,
        "checks": stored(change.checks.as_deref()),
        "video_boundaries": stored(change.boundaries.as_deref()),
        "old_version_id": change.old_version_id,
        "new_version_id": change.new_version_id,
        "exported": exported.is_done,
    })
}

fn job_state(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Succeeded => "succeeded",
        JobState::Failed => "failed",
        JobState::Cancelled => "cancelled",
    }
}

pub(crate) fn job_json(job: &JobRow) -> Value {
    json!({
        "id": job.id,
        "kind": job.job.kind,
        "target": stored(Some(&job.job.target)),
        "state": job_state(job.state),
        "progress": job.progress,
        "error": job.error,
        "created_at": job.created_at,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
    })
}

async fn list_streams(
    State(state): State<ApiState>,
    Query(paging): Query<Paging>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        let total = database.count_rows(Listing::Streams).map_err(store_error)?;
        let rows = database
            .list_streams(paging.limit(), paging.offset())
            .map_err(store_error)?;
        Ok(paging.envelope(total, rows.iter().map(stream_json).collect()))
    })
    .await
}

async fn stream_detail(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        let stream = database.stream_status(id).map_err(store_error)?;
        Ok(ok(stream_json(&stream.ok_or_else(ApiError::not_found)?)))
    })
    .await
}

/// Runs a state change on a stream, and returns the stream.
async fn change_stream(
    state: ApiState,
    id: i64,
    change: impl FnOnce(&Library, &str) -> Result<(), AcquireError> + Send + 'static,
) -> Result<Json<Envelope>, ApiError> {
    let library = state.library.clone();
    let database = state.database.clone();
    spawn_blocking(move || {
        let video_id = {
            let guard = lock(&database).map_err(|error| ApiError::internal(&error.to_string()))?;
            let stream = guard.stream_status(id).map_err(store_error)?;
            stream.ok_or_else(ApiError::not_found)?.video_id
        };
        change(&library, &video_id)?;
        let guard = lock(&database).map_err(|error| ApiError::internal(&error.to_string()))?;
        let stream = guard.stream_status(id).map_err(store_error)?;
        Ok(ok(stream_json(&stream.ok_or_else(ApiError::not_found)?)))
    })
    .await
    .map_err(|error| ApiError::internal(&error.to_string()))?
}

async fn start_stream(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    change_stream(state, id, |library, video| {
        library.start_stream(video, now_ms()).map(drop)
    })
    .await
}

async fn stop_stream(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    change_stream(state, id, |library, video| {
        library.stop_stream(video).map(drop)
    })
    .await
}

async fn list_changes(
    State(state): State<ApiState>,
    Query(paging): Query<Paging>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        let total = database.count_rows(Listing::Changes).map_err(store_error)?;
        let rows = database
            .list_changes(paging.limit(), paging.offset())
            .map_err(store_error)?;
        Ok(paging.envelope(total, changes_json(database, &rows)?))
    })
    .await
}

async fn list_jobs(
    State(state): State<ApiState>,
    Query(paging): Query<Paging>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        let total = database.count_rows(Listing::Jobs).map_err(store_error)?;
        let rows = database
            .list_jobs(paging.limit(), paging.offset())
            .map_err(store_error)?;
        Ok(paging.envelope(total, rows.iter().map(job_json).collect()))
    })
    .await
}

async fn get_job(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        let job = database
            .job(id)
            .map_err(store_error)?
            .ok_or_else(ApiError::not_found)?;
        Ok(ok(job_json(&job)))
    })
    .await
}

async fn cancel_job(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    with_database(&state.database, move |database| {
        database
            .job(id)
            .map_err(store_error)?
            .ok_or_else(ApiError::not_found)?;
        let cancelled = database.cancel_job(id, now_ms()).map_err(store_error)?;
        if !cancelled {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "invalid_request",
                "the job has finished",
            ));
        }
        Ok(ok(json!({ "id": id, "state": "cancelled" })))
    })
    .await
}

/// Streams live updates. Proxies are asked not to buffer them, and the keep-alive comments
/// hold the connection open through idle proxies.
async fn events(State(state): State<ApiState>) -> impl IntoResponse {
    let stream = Sse::new(state.events.subscribe()).keep_alive(KeepAlive::default());
    (
        [(HeaderName::from_static("x-accel-buffering"), "no")],
        stream,
    )
}

/// Returns whether a request comes from a page of another site. Browsers set `Origin` on such
/// requests, and the CLI sends none.
fn is_foreign(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return false;
    };
    let origin_host = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"))
        .map(|(_, host)| host);
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    origin_host.is_none() || origin_host != host
}

/// Whether a path is the API's, rather than a page of the Web UI.
fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// Returns whether a browser says that a page of another site made the request. It says so on
/// every request, reads included, which carry no `Origin`. The CLI says nothing.
fn is_cross_site(headers: &HeaderMap) -> bool {
    headers
        .get(FETCH_SITE)
        .is_some_and(|site| site != "same-origin" && site != "none")
}

/// Refuses a read that starts work unless it surely comes from the Web UI, the CLI or a person's
/// address bar. Browsers leave `Sec-Fetch-Site` out over plain HTTP to anything but loopback, so
/// its absence proves nothing, and the caller must then say who it is.
pub(crate) fn check_own_request(headers: &HeaderMap) -> Result<(), ApiError> {
    if headers.contains_key(CLIENT) || headers.contains_key(FETCH_SITE) {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::FORBIDDEN,
        "forbidden",
        "this read starts work, so it needs the header X-Dalsegno-Client",
    ))
}

/// Refuses state changes from other sites, whatever a proxy in front lets through (D-20), and
/// their reads of the API, as some reads run yt-dlp or ffmpeg. Pages stay open to links.
async fn reject_foreign_origin(request: Request, next: Next) -> Response {
    let changes_state = !matches!(*request.method(), Method::GET | Method::HEAD);
    let headers = request.headers();
    let is_refused = (changes_state && is_foreign(headers))
        || (is_api_path(request.uri().path()) && is_cross_site(headers));
    if is_refused {
        return ApiError::new(StatusCode::FORBIDDEN, "forbidden", "foreign origin").into_response();
    }
    next.run(request).await
}

/// Whether a `Host` header names this service: loopback, an address, or the public URL's host.
/// A name that only resolves here, as a DNS-rebinding page uses, is not one of them.
fn is_known_host(host: &str, public_host: Option<&str>) -> bool {
    // Userinfo is no part of a Host header, and would hide the name that follows it.
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    if authority.as_str().contains('@') {
        return false;
    }
    let name = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    name == "localhost" || name.parse::<IpAddr>().is_ok() || public_host == Some(name.as_str())
}

/// Refuses requests for a host this service does not answer to. The host is the `Host` header,
/// or the request's authority as HTTP/2 sends it. A request with neither, which no browser
/// sends, passes.
async fn reject_unknown_host(
    State(state): State<ApiState>,
    request: Request,
    next: Next,
) -> Response {
    let header_host = request
        .headers()
        .get(header::HOST)
        .map(|host| host.to_str().unwrap_or_default().to_string());
    let host = header_host.or_else(|| request.uri().authority().map(ToString::to_string));
    let is_known = host.is_none_or(|host| is_known_host(&host, state.public_host.as_deref()));
    if !is_known {
        return ApiError::new(StatusCode::FORBIDDEN, "forbidden", "unknown host").into_response();
    }
    next.run(request).await
}

/// What every response tells the browser: no other site may frame the Web UI and trick a click,
/// a page loads only what this service serves, and a type is never guessed. Styles are allowed
/// inline, as the UI places marks with `style` attributes.
const SECURITY_HEADERS: [(HeaderName, HeaderValue); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
             object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        ),
    ),
    (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    (
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    ),
    (
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    ),
];

async fn add_security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().extend(SECURITY_HEADERS);
    response
}

/// Answers what no endpoint does: an unknown API path in the envelope, and any other page read
/// with the Web UI.
async fn unknown_route(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    let is_read = matches!(method, Method::GET | Method::HEAD);
    if is_api_path(path) || !is_read {
        return ApiError::not_found().into_response();
    }
    crate::ui::respond(path)
}

/// Builds the API.
pub fn router(state: ApiState) -> Router {
    let api = Router::new()
        .route("/streams", get(list_streams).post(add_stream))
        .route("/streams/{id}", get(stream_detail).patch(patch_stream))
        .route("/streams/{id}/storage", get(stream_storage))
        .route("/streams/{id}/storage/samples", get(stream_storage_samples))
        .route("/streams/{id}/link", post(link_stream))
        .route("/streams/{id}/start", post(start_stream))
        .route("/streams/{id}/stop", post(stop_stream))
        .route("/programs", get(list_programs).post(create_program))
        .route("/programs/{id}", get(program_detail).put(put_program))
        .route("/programs/{id}/versions", get(list_versions))
        .route("/programs/{id}/changes", get(list_program_changes))
        .route(
            "/programs/{id}/known-clips",
            get(list_known_clips).post(add_known_clip),
        )
        .route(
            "/programs/{id}/known-clips/{clip}",
            delete(remove_known_clip),
        )
        .route("/changes", get(list_changes))
        .route("/changes/{id}", get(change_detail))
        .route("/changes/{id}/diff", get(change_diff))
        .route("/changes/{id}/dismiss", post(dismiss_change))
        .route("/clips", post(create_clip))
        .route("/clips/{id}", get(clip_detail).patch(patch_clip))
        .route("/clips/{id}/candidates", get(clip_candidates))
        .route("/clips/{id}/preview", get(clip_preview))
        .route("/clips/{id}/sheet", get(clip_sheet))
        .route("/clips/{id}/export", get(get_export).post(post_export))
        .route("/clips/{id}/poster", get(get_poster))
        .route("/jobs", get(list_jobs).post(create_job))
        .route("/jobs/{id}", get(get_job))
        .route("/jobs/{id}/cancel", post(cancel_job))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/doctor", get(doctor))
        .route("/events", get(events));
    Router::new()
        .nest("/api/v1", api)
        .fallback(unknown_route)
        .layer(middleware::from_fn(reject_foreign_origin))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            reject_unknown_host,
        ))
        .layer(middleware::from_fn(add_security_headers))
        .with_state(state)
}

#[cfg(test)]
pub(crate) mod tests;
