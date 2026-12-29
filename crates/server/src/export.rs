//! Exporting a clip: what is proposed for it, the job that builds and publishes it, and one
//! frame to choose an addition's poster by (FR-U5, FR-C1).

use crate::api::{ApiError, ApiState, Envelope, job_json, ok};
use crate::changes::clip_json;
use crate::operations::{invalid, parse_body};
use crate::runner::now_ms;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono_tz::Tz;
use dalsegno_app::acquisition::Library;
use dalsegno_app::catalog::{MAX_TAG_BYTES, has_control, has_control_in_lines};
use dalsegno_app::error::AcquireError;
use dalsegno_app::export::{
    Destination, EXPORT, ExportRequest, ExportTarget, check_export, export_proposal, find_tools,
    given_name, is_built_only,
};
use dalsegno_app::fetch::lock;
use dalsegno_store::clips::ClipState;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

fn internal(error: impl ToString) -> ApiError {
    ApiError::internal(&error.to_string())
}

/// A clip, what exporting it would make, and the export job waiting or running for it.
fn export_json(
    library: &Library,
    destination: Option<&Destination>,
    zone: Tz,
    id: i64,
) -> Result<Value, ApiError> {
    let shared = library.database();
    let clip = lock(&shared)
        .map_err(internal)?
        .clip_status(id)
        .map_err(internal)?
        .ok_or_else(ApiError::not_found)?;
    let proposal = match clip.state {
        ClipState::Draft => Some(export_proposal(
            library,
            id,
            &ExportRequest::default(),
            zone,
        )?),
        ClipState::Exported => None,
    };
    let job = lock(&shared)
        .map_err(internal)?
        .active_clip_job(EXPORT, id)
        .map_err(internal)?;
    Ok(json!({
        "clip": clip_json(&clip),
        "built_only": is_built_only(library, id)?,
        "proposal": proposal,
        "job": job.as_ref().map(job_json),
        "library": destination.is_some(),
        "plex": destination.is_some_and(|destination| destination.plex.is_some()),
    }))
}

/// Shows what exporting a clip would make.
pub(crate) async fn get_export(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
) -> Result<Json<Envelope>, ApiError> {
    let library = state.library.clone();
    let destination = state.services.destination.clone();
    let zone = state.services.settings.current().timezone;
    spawn_blocking(move || export_json(&library, destination.as_ref(), zone, id).map(ok))
        .await
        .map_err(internal)?
}

/// Refuses what the request itself gets wrong, before the clip is looked at.
fn check_request(request: &ExportRequest) -> Result<(), ApiError> {
    if let Some(name) = &request.name {
        given_name(name).map_err(|error| invalid(&format!("the name is not usable: {error}")))?;
    }
    let tags = &request.tags;
    let is_long = [&tags.artist, &tags.date, &tags.description]
        .into_iter()
        .flatten()
        .any(|tag| tag.len() > MAX_TAG_BYTES);
    if is_long {
        return Err(invalid("a tag is too long"));
    }
    let has_bad_line = [&tags.artist, &tags.date]
        .into_iter()
        .flatten()
        .any(|tag| has_control(tag));
    if has_bad_line
        || tags
            .description
            .as_deref()
            .is_some_and(has_control_in_lines)
    {
        return Err(invalid("a tag holds a control character"));
    }
    if request
        .poster_seconds
        .is_some_and(|seconds| !seconds.is_finite() || seconds < 0.0)
    {
        return Err(invalid("the poster time must be 0 or more"));
    }
    Ok(())
}

/// Queues the export of a clip, after checking that it can succeed, and answers 202 with what
/// `GET` shows, the job included.
pub(crate) async fn post_export(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
    body: Bytes,
) -> Result<(StatusCode, Json<Envelope>), ApiError> {
    let request: ExportRequest = if body.is_empty() {
        ExportRequest::default()
    } else {
        parse_body(&body)?
    };
    check_request(&request)?;
    let library = state.library.clone();
    let destination = state.services.destination.clone();
    let zone = state.services.settings.current().timezone;
    spawn_blocking(move || {
        check_export(&library, id, &request, destination.as_ref(), zone)?;
        let job = ExportTarget { clip: id, request }.job()?;
        let shared = library.database();
        let queued = lock(&shared)
            .map_err(internal)?
            .enqueue_clip_job_once(&job, id, now_ms())
            .map_err(internal)?;
        if queued.is_none() {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "export_running",
                "an export of this clip is already waiting or running",
            ));
        }
        let body = export_json(&library, destination.as_ref(), zone, id)?;
        Ok((StatusCode::ACCEPTED, ok(body)))
    })
    .await
    .map_err(internal)?
}

/// Where in a draft the frame is, in seconds from its start.
#[derive(Debug, Deserialize)]
pub(crate) struct PosterQuery {
    at: Option<f64>,
}

/// Serves one frame of a draft as a JPEG, read from stored video only.
pub(crate) async fn get_poster(
    State(state): State<ApiState>,
    Path(id): Path<i64>,
    Query(query): Query<PosterQuery>,
) -> Result<Response, ApiError> {
    let at = query
        .at
        .ok_or_else(|| invalid("give at, in seconds from the start"))?;
    let tools = find_tools()?;
    let _permit = state.posters.acquire().await.map_err(internal)?;
    let bytes = state
        .library
        .poster_frame(&tools, id, at)
        .await
        .map_err(|error| match error {
            AcquireError::NotFound(_) => ApiError::not_found(),
            other => other.into(),
        })?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from(bytes),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use crate::api::tests::{Fixture, fixture, get_json, send_body};
    use axum::http::StatusCode;
    use dalsegno_app::fetch::lock;
    use dalsegno_store::changes::NewVersion;
    use dalsegno_store::fragments::{FragmentRow, HeadSample};
    use dalsegno_store::programs::NewProgram;
    use serde_json::json;

    const START: f64 = 1_000.0;
    const NAMED_AT_MS: i64 = 1_793_372_160_000;
    const CYCLE_PERIOD: f64 = 100.0;

    /// One stored audio fragment, dated by a head sample.
    fn store_audio(fixture: &Fixture) {
        let database = lock(&fixture.state.database).unwrap();
        database
            .put_fragment(&FragmentRow {
                stream_id: fixture.stream,
                itag: 140,
                sq: 100,
                stream_time: START,
                duration: 5.0,
                size: 1,
                fetched_at: 0,
            })
            .unwrap();
        database
            .put_head_sample(&HeadSample {
                stream_id: fixture.stream,
                observed_at: NAMED_AT_MS,
                head_sq: 100,
                head_time: START,
            })
            .unwrap();
    }

    /// A draft cycle of `length` seconds from a version whose period is `CYCLE_PERIOD`.
    fn cycle(fixture: &Fixture, length: f64) -> i64 {
        store_audio(fixture);
        let database = lock(&fixture.state.database).unwrap();
        let program = database
            .insert_program(&NewProgram {
                short_name: "Example TV".to_string(),
                channel_id: None,
                name_template: "{name} {datetime}{suffix} ({year})".to_string(),
                addition_suffix: "x".to_string(),
                artist: None,
                content_date: None,
                description: None,
                audio_language: None,
                output_dir: "Example TV".to_string(),
            })
            .unwrap();
        let version = database
            .insert_version(&NewVersion {
                program_id: program,
                stream_id: fixture.stream,
                period: CYCLE_PERIOD,
                anchor_time: 0.0,
                seen_at: 0,
                on_air_from: 0.0,
            })
            .unwrap();
        database
            .connection()
            .execute(
                "INSERT INTO clips (state, kind, stream_id, version_id, start_time, end_time,
                                    video_itag, audio_itag, sq_first, sq_last, duration, metadata)
                 VALUES ('draft', 'cycle', ?1, ?2, ?3, ?4, 248, 140, 100, 101, ?5, '{}')",
                (fixture.stream, version, START, START + length, length),
            )
            .unwrap();
        database.connection().last_insert_rowid()
    }

    /// A draft addition over one stored audio fragment, dated by a head sample.
    fn draft(fixture: &Fixture, state: &str) -> i64 {
        store_audio(fixture);
        let database = lock(&fixture.state.database).unwrap();
        let (name, output) = if state == "exported" {
            ("'Done (2026)'", "'/library/Example TV/Done (2026)'")
        } else {
            ("NULL", "NULL")
        };
        database
            .connection()
            .execute_batch(&format!(
                "INSERT INTO clips (state, kind, stream_id, start_time, end_time, name,
                                    video_itag, audio_itag, sq_first, sq_last, duration,
                                    metadata, output_path)
                 VALUES ('{state}', 'addition', {}, {START}, {}, {name}, 248, 140, 100, 101,
                         6.0, '{{}}', {output})",
                fixture.stream,
                START + 6.0,
            ))
            .unwrap();
        database.connection().last_insert_rowid()
    }

    fn uri(id: i64) -> String {
        format!("/api/v1/clips/{id}/export")
    }

    #[tokio::test]
    async fn a_draft_shows_what_its_export_would_make() {
        let fixture = fixture();
        let id = draft(&fixture, "draft");

        let (status, body) = get_json(&fixture, &uri(id)).await;

        assert_eq!(status, StatusCode::OK);
        let data = &body["data"];
        assert_eq!(data["clip"]["state"], "draft");
        assert_eq!(data["proposal"]["kind"], "addition");
        assert_eq!(data["proposal"]["duration"], 6.0);
        assert_eq!(data["proposal"]["poster_seconds"], 3.0);
        assert_eq!(data["proposal"]["named_at"], NAMED_AT_MS / 1000);
        assert!(
            data["proposal"]["name"]
                .as_str()
                .unwrap()
                .starts_with("Example TV ")
        );
        assert_eq!(
            (data["job"].clone(), data["library"].clone()),
            (json!(null), json!(false))
        );
    }

    #[tokio::test]
    async fn a_cycle_proposal_carries_its_period() {
        let fixture = fixture();
        let id = cycle(&fixture, CYCLE_PERIOD);

        let (status, body) = get_json(&fixture, &uri(id)).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["proposal"]["period"], CYCLE_PERIOD);
        let addition = draft(&fixture, "draft");
        let (_, body) = get_json(&fixture, &uri(addition)).await;
        assert_eq!(body["data"]["proposal"]["period"], json!(null));
    }

    #[tokio::test]
    async fn a_cycle_off_its_period_needs_accept_length() {
        let fixture = fixture();
        let id = cycle(&fixture, CYCLE_PERIOD + 30.0);

        let (refused, body) =
            send_body(&fixture, "POST", &uri(id), json!({"publish": false})).await;
        let (accepted, _) = send_body(
            &fixture,
            "POST",
            &uri(id),
            json!({"publish": false, "accept_length": true}),
        )
        .await;

        assert_eq!(refused, StatusCode::CONFLICT);
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("accept_length")
        );
        assert_eq!(accepted, StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn an_exported_clip_has_nothing_to_propose() {
        let fixture = fixture();
        let id = draft(&fixture, "exported");

        let (status, body) = get_json(&fixture, &uri(id)).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["proposal"], json!(null));
        assert_eq!(body["data"]["clip"]["name"], "Done (2026)");
        assert_eq!(body["data"]["built_only"], false);
    }

    #[tokio::test]
    async fn an_unknown_clip_is_not_found() {
        let fixture = fixture();

        let (status, _) = get_json(&fixture, &uri(99)).await;
        let (posted, _) = send_body(&fixture, "POST", &uri(99), json!({"publish": false})).await;

        assert_eq!(
            (status, posted),
            (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND)
        );
    }

    #[tokio::test]
    async fn an_export_is_queued_once() {
        let fixture = fixture();
        let id = draft(&fixture, "draft");
        let body = json!({"publish": false, "artist": "Someone"});

        let (status, queued) = send_body(&fixture, "POST", &uri(id), body.clone()).await;
        let (again, refused) = send_body(&fixture, "POST", &uri(id), body).await;

        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(queued["data"]["job"]["kind"], "export");
        assert_eq!(queued["data"]["job"]["state"], "queued");
        assert_eq!(
            queued["data"]["job"]["target"]["request"]["artist"],
            "Someone"
        );
        assert_eq!(again, StatusCode::CONFLICT);
        assert_eq!(refused["error"]["code"], "export_running");
    }

    #[tokio::test]
    async fn publishing_with_no_library_is_refused() {
        let fixture = fixture();
        let id = draft(&fixture, "draft");

        let (status, body) = send_body(&fixture, "POST", &uri(id), json!({})).await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("no library")
        );
    }

    #[tokio::test]
    async fn a_clip_already_in_the_library_is_not_exported_again() {
        let fixture = fixture();
        let id = draft(&fixture, "exported");

        let (status, _) = send_body(&fixture, "POST", &uri(id), json!({"publish": false})).await;

        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn a_taken_name_is_a_conflict() {
        let fixture = fixture();
        draft(&fixture, "exported");
        let id = draft(&fixture, "draft");

        let (status, body) = send_body(
            &fixture,
            "POST",
            &uri(id),
            json!({"publish": false, "name": "Done (2026)"}),
        )
        .await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "name_taken");
    }

    #[tokio::test]
    async fn a_bad_request_is_refused_before_the_clip_is_read() {
        let fixture = fixture();
        let id = draft(&fixture, "draft");

        for body in [
            json!({"name": "../escape"}),
            json!({"poster_seconds": -1.0}),
            json!({"artist": "a\u{0}b"}),
            json!({"description": "a\u{1b}[31mb"}),
            json!({"description": "x".repeat(5000)}),
            json!({"publish": "yes"}),
        ] {
            let (status, _) = send_body(&fixture, "POST", &uri(id), body.clone()).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
    }

    #[tokio::test]
    async fn a_poster_needs_its_time() {
        let fixture = fixture();
        let id = draft(&fixture, "draft");

        let (status, _) = get_json(&fixture, &format!("/api/v1/clips/{id}/poster")).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
