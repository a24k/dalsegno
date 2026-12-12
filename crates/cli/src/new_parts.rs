//! The new parts of a change as the service reports them now: whether their first airing is
//! stored, and where they lie in the latest cycle (FR-C1).

use crate::remote::text;
use anyhow::{Context, bail};
use serde_json::Value;

fn number(row: &Value, key: &str) -> f64 {
    row[key].as_f64().unwrap_or(0.0)
}

/// The new regions of a change's detail.
pub(crate) fn new_parts(detail: &Value) -> Vec<Value> {
    detail["regions"]
        .as_array()
        .map_or(&[][..], |list| &list[..])
        .iter()
        .filter(|region| text(region, "class") == "new")
        .cloned()
        .collect()
}

fn video_text(region: &Value) -> &'static str {
    match region["video"].as_str() {
        Some("stored") => "video stored",
        Some("partial") => "video partly stored",
        _ => "video not stored",
    }
}

fn dvr_text(region: &Value) -> &'static str {
    match region["first_airing_in_dvr"].as_bool() {
        Some(true) => "first airing in the DVR",
        Some(false) => "first airing out of the DVR",
        None => "first airing not dated",
    }
}

fn reason_text(reason: Option<&str>) -> &'static str {
    match reason {
        Some("reshaped") => "a later change removed its start or its end",
        Some("other_stream") => "the version on air is on another stream",
        Some("not_followed") => "the stream has not been followed",
        Some("no_new_version") => "the change made no new version",
        _ => "unknown",
    }
}

/// A length change within this is the edges' own uncertainty, not a change, so it is not shown.
/// It matches the edge tolerance of the lineage carry.
const LENGTH_TOLERANCE_SECONDS: f64 = 3.0;

fn latest_text(region: &Value) -> String {
    let latest = &region["latest"];
    if latest["state"] == "placed" {
        let changed = if latest["changed_inside"].as_bool().unwrap_or(false) {
            let first = number(region, "end") - number(region, "start");
            let now = number(latest, "end") - number(latest, "start");
            let difference = now - first;
            if difference.abs() > LENGTH_TOLERANCE_SECONDS {
                format!("; a later change altered its inside, {difference:+.1} s long")
            } else {
                "; a later change altered its inside".to_owned()
            }
        } else {
            String::new()
        };
        format!(
            "latest cycle {:.1}..{:.1} s (version {}){changed}",
            number(latest, "start"),
            number(latest, "end"),
            latest["version"],
        )
    } else {
        format!(
            "not in the latest cycle: {}",
            reason_text(latest["reason"].as_str())
        )
    }
}

/// One line for each new part, and where it lies now.
pub(crate) fn new_parts_text(detail: &Value) -> String {
    let lines: String = new_parts(detail)
        .iter()
        .map(|region| {
            format!(
                "  region {}  {:.1}..{:.1} s  {}, {}\n    {}\n",
                region["id"],
                number(region, "start"),
                number(region, "end"),
                video_text(region),
                dvr_text(region),
                latest_text(region),
            )
        })
        .collect();
    if lines.is_empty() {
        lines
    } else {
        format!("new parts\n{lines}")
    }
}

/// Where a new part of a change lies in the latest cycle.
pub(crate) fn latest_span(detail: &Value, region: i64) -> anyhow::Result<(f64, f64)> {
    let found = new_parts(detail)
        .into_iter()
        .find(|part| part["id"] == region)
        .with_context(|| format!("region {region} is not a new part of this change"))?;
    let latest = &found["latest"];
    if latest["state"] != "placed" {
        bail!(
            "region {region} is not in the latest cycle: {}",
            reason_text(latest["reason"].as_str())
        );
    }
    Ok((number(latest, "start"), number(latest, "end")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detail() -> Value {
        json!({ "regions": [
            { "id": 1, "class": "existing", "start": 0.0, "end": 100.0 },
            { "id": 2, "class": "new", "start": 100.0, "end": 160.0, "video": "stored",
              "first_airing_in_dvr": true,
              "latest": { "state": "placed", "start": 9100.0, "end": 9160.0, "version": 4,
                          "changed_inside": false } },
            { "id": 3, "class": "new", "start": 200.0, "end": 260.0, "video": "missing",
              "first_airing_in_dvr": false,
              "latest": { "state": "unplaced", "reason": "reshaped" } },
            { "id": 4, "class": "new", "start": 300.0, "end": 400.0, "video": "partial",
              "first_airing_in_dvr": null,
              "latest": { "state": "placed", "start": 9300.0, "end": 9395.9, "version": 4,
                          "changed_inside": true } },
        ]})
    }

    #[test]
    fn each_new_part_says_what_is_stored_and_where_it_is_now() {
        assert_eq!(
            new_parts_text(&detail()),
            "new parts\n\
             \x20 region 2  100.0..160.0 s  video stored, first airing in the DVR\n\
             \x20   latest cycle 9100.0..9160.0 s (version 4)\n\
             \x20 region 3  200.0..260.0 s  video not stored, first airing out of the DVR\n\
             \x20   not in the latest cycle: a later change removed its start or its end\n\
             \x20 region 4  300.0..400.0 s  video partly stored, first airing not dated\n\
             \x20   latest cycle 9300.0..9395.9 s (version 4); a later change altered its inside, \
             -4.1 s long\n"
        );
    }

    #[test]
    fn a_part_altered_inside_at_the_same_length_gives_no_length() {
        let region = json!({ "start": 100.0, "end": 160.0,
            "latest": { "state": "placed", "start": 9100.0, "end": 9159.98, "version": 4,
                        "changed_inside": true } });

        assert_eq!(
            latest_text(&region),
            "latest cycle 9100.0..9160.0 s (version 4); a later change altered its inside"
        );
    }

    #[test]
    fn a_change_with_no_new_part_shows_nothing() {
        assert_eq!(new_parts_text(&json!({ "regions": [] })), "");
    }

    #[test]
    fn the_latest_span_of_a_placed_part_is_given() {
        assert_eq!(latest_span(&detail(), 2).unwrap(), (9_100.0, 9_160.0));
    }

    #[test]
    fn a_part_with_no_place_or_not_new_is_refused() {
        let reshaped = latest_span(&detail(), 3).unwrap_err().to_string();
        assert!(reshaped.contains("removed its start"), "{reshaped}");
        assert!(latest_span(&detail(), 1).is_err());
    }
}
