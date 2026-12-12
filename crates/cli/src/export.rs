//! Exporting a clip through the service (FR-C1, FR-U5).

use crate::editor::wait_for_job;
use crate::remote::{print_json, text};
use anyhow::anyhow;
use dalsegno_app::remote::ApiClient;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// A whole cycle can take hours to fetch and build.
const EXPORT_LIMIT: Duration = Duration::from_secs(12 * 3600);

/// What `dalsegno export` was given beyond the clip.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ExportOptions {
    pub(crate) name: Option<String>,
    pub(crate) artist: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) poster: Option<f64>,
    pub(crate) override_air_time: bool,
    pub(crate) accept_length: bool,
    pub(crate) no_publish: bool,
}

/// The body of `POST /clips/{id}/export`. What was not given is left for the service to propose.
fn export_body(options: &ExportOptions) -> Value {
    let given = [
        ("name", options.name.clone().map(Value::from)),
        ("artist", options.artist.clone().map(Value::from)),
        ("date", options.date.clone().map(Value::from)),
        ("description", options.description.clone().map(Value::from)),
        ("poster_seconds", options.poster.map(Value::from)),
    ];
    let body: Map<String, Value> = given
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key.to_string(), value)))
        .chain([
            (
                "override_air_time".to_string(),
                json!(options.override_air_time),
            ),
            ("accept_length".to_string(), json!(options.accept_length)),
            ("publish".to_string(), json!(!options.no_publish)),
        ])
        .collect();
    Value::Object(body)
}

/// Where a clip ended up, in words.
fn export_text(clip: &Value) -> String {
    let plex = match text(clip, "plex_status") {
        "none" => "not asked".to_string(),
        other => other.to_string(),
    };
    format!(
        "clip {}  {}\nname: {}\nfolder: {}\nplex: {plex}\n",
        clip["id"],
        text(clip, "state"),
        text(clip, "name"),
        text(clip, "output_path"),
    )
}

/// Queues a clip's export, waits for it, and shows where the clip ended up.
pub(crate) async fn export(
    client: &ApiClient,
    clip: i64,
    options: &ExportOptions,
    json: bool,
) -> anyhow::Result<()> {
    let path = format!("/clips/{clip}/export");
    let queued = client.post_json(&path, &export_body(options)).await?;
    let job = queued["job"]["id"]
        .as_i64()
        .ok_or_else(|| anyhow!("the service queued no job"))?;
    wait_for_job(client, job, EXPORT_LIMIT).await?;
    let done = client.get(&path).await?;
    if json {
        return print_json(&done);
    }
    print!("{}", export_text(&done["clip"]));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_given_is_sent() {
        let body = export_body(&ExportOptions {
            artist: Some("Someone".to_string()),
            poster: Some(42.0),
            no_publish: true,
            ..ExportOptions::default()
        });

        assert_eq!(
            body,
            json!({
                "artist": "Someone",
                "poster_seconds": 42.0,
                "override_air_time": false,
                "accept_length": false,
                "publish": false,
            })
        );
    }

    #[test]
    fn a_published_clip_shows_its_folder_and_plex() {
        let clip = json!({
            "id": 7, "state": "exported", "name": "Example TV 20261201-2138 追加分 (2026)",
            "output_path": "/library/Example TV/x", "plex_status": "none",
        });

        assert_eq!(
            export_text(&clip),
            "clip 7  exported\nname: Example TV 20261201-2138 追加分 (2026)\n\
             folder: /library/Example TV/x\nplex: not asked\n"
        );
    }
}
