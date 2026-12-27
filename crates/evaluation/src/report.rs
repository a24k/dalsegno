//! Scores per kind of case, and how they compare with stored ones.

use crate::cases::{Kind, case};
use crate::trial::{Outcome, Overlap, run};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// A share may fall by this much, and a time grow by `SECONDS_SLACK`, before it counts as worse,
/// as processors round differently.
const SHARE_SLACK: f64 = 0.005;
const SECONDS_SLACK: f64 = 0.2;

/// The scores of one kind of case, over all its trials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Score {
    /// The kind of case.
    pub kind: Kind,
    /// Cases run.
    pub trials: usize,
    /// New stretches in them.
    pub additions: usize,
    /// New stretches reported over at least half their length.
    pub additions_found: usize,
    /// Regions reported as new where nothing changed.
    pub false_regions: usize,
    /// Share of the audio reported as new that is new.
    pub added_precision: Option<f64>,
    /// Share of the new audio that is reported.
    pub added_recall: Option<f64>,
    /// Share of the new audio that is reported with the right class.
    #[serde(default)]
    pub added_classed: Option<f64>,
    /// Share of the audio reported as deleted that is gone.
    pub removed_precision: Option<f64>,
    /// Share of the deleted audio that is reported.
    pub removed_recall: Option<f64>,
    /// Mean error of the edges of found stretches, in seconds.
    pub edge_error_mean: Option<f64>,
    /// Largest error of those edges, in seconds.
    pub edge_error_max: Option<f64>,
    /// Trials in which every self-check passed.
    pub checked: usize,
    /// Trials whose change raised a signal. `None` for a kind with no change.
    pub signalled: Option<usize>,
    /// Signals where nothing changed.
    pub false_signals: usize,
    /// Trials in which no period was found.
    pub periods_missed: usize,
    /// Largest error of the periods found, in seconds.
    pub period_error_max: Option<f64>,
}

/// The scores of every kind of case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Trials of each kind.
    pub trials: usize,
    /// One score per kind.
    pub scores: Vec<Score>,
}

fn rounded(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

fn share(part: f64, whole: f64) -> Option<f64> {
    // An empty sum is -0, which would show.
    (whole > 0.0).then(|| rounded(part / whole, 3) + 0.0)
}

fn largest(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.max_by(f64::total_cmp).map(|value| rounded(value, 1))
}

fn total(outcomes: &[Outcome], part: impl Fn(&Outcome) -> Overlap) -> Overlap {
    outcomes
        .iter()
        .map(part)
        .fold(Overlap::default(), |sum, next| Overlap {
            reported: sum.reported + next.reported,
            expected: sum.expected + next.expected,
            shared: sum.shared + next.shared,
        })
}

fn score(kind: Kind, outcomes: &[Outcome]) -> Score {
    let added = total(outcomes, |outcome| outcome.added);
    let removed = total(outcomes, |outcome| outcome.removed);
    let edges: Vec<f64> = outcomes
        .iter()
        .flat_map(|outcome| outcome.edge_errors.iter().copied())
        .collect();
    let count = |holds: fn(&Outcome) -> bool| outcomes.iter().filter(|one| holds(one)).count();
    Score {
        kind,
        trials: outcomes.len(),
        additions: outcomes.iter().map(|outcome| outcome.additions).sum(),
        additions_found: outcomes.iter().map(|outcome| outcome.additions_found).sum(),
        false_regions: outcomes.iter().map(|outcome| outcome.false_regions).sum(),
        added_precision: share(added.shared, added.reported),
        added_recall: share(added.shared, added.expected),
        added_classed: share(
            outcomes.iter().map(|outcome| outcome.classed).sum(),
            added.expected,
        ),
        removed_precision: share(removed.shared, removed.reported),
        removed_recall: share(removed.shared, removed.expected),
        edge_error_mean: (!edges.is_empty())
            .then(|| rounded(edges.iter().sum::<f64>() / edges.len() as f64, 1)),
        edge_error_max: largest(edges.iter().copied()),
        checked: count(|outcome| outcome.is_checked),
        signalled: kind
            .is_change()
            .then(|| count(|outcome| outcome.is_signalled == Some(true))),
        false_signals: outcomes.iter().map(|outcome| outcome.false_signals).sum(),
        periods_missed: count(|outcome| outcome.period_error.is_none()),
        period_error_max: largest(outcomes.iter().filter_map(|outcome| outcome.period_error)),
    }
}

/// Runs `trials` cases of every kind in `kinds`.
pub fn evaluate(kinds: &[Kind], trials: usize) -> Report {
    let scores = kinds
        .iter()
        .map(|kind| {
            let outcomes: Vec<Outcome> = (0..trials as u64)
                .map(|seed| run(&case(*kind, seed), seed))
                .collect();
            score(*kind, &outcomes)
        })
        .collect();
    Report { trials, scores }
}

/// One score that moved.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// The kind of case.
    pub kind: Kind,
    /// Which score.
    pub name: &'static str,
    /// The stored value.
    pub before: Option<f64>,
    /// The value now.
    pub after: Option<f64>,
    /// Whether it got worse.
    pub is_worse: bool,
}

/// Name, value, whether more is better, and how far it may move.
type Measure = (&'static str, Option<f64>, bool, f64);

fn measures(score: &Score) -> [Measure; 14] {
    let count = |value: usize| Some(value as f64);
    [
        ("additions found", count(score.additions_found), true, 0.0),
        ("false regions", count(score.false_regions), false, 0.0),
        ("added precision", score.added_precision, true, SHARE_SLACK),
        ("added recall", score.added_recall, true, SHARE_SLACK),
        ("added classed", score.added_classed, true, SHARE_SLACK),
        (
            "removed precision",
            score.removed_precision,
            true,
            SHARE_SLACK,
        ),
        ("removed recall", score.removed_recall, true, SHARE_SLACK),
        (
            "mean edge error",
            score.edge_error_mean,
            false,
            SECONDS_SLACK,
        ),
        (
            "largest edge error",
            score.edge_error_max,
            false,
            SECONDS_SLACK,
        ),
        ("self-checks passed", count(score.checked), true, 0.0),
        (
            "changes signalled",
            score.signalled.and_then(count),
            true,
            0.0,
        ),
        ("false signals", count(score.false_signals), false, 0.0),
        ("periods missed", count(score.periods_missed), false, 0.0),
        (
            "largest period error",
            score.period_error_max,
            false,
            SECONDS_SLACK,
        ),
    ]
}

/// Lists what moved from `before` to `after`, kind by kind. A kind in only one of them is skipped.
pub fn differences(before: &Report, after: &Report) -> Vec<Difference> {
    after
        .scores
        .iter()
        .filter_map(|now| {
            let then = before.scores.iter().find(|score| score.kind == now.kind)?;
            Some((then, now))
        })
        .flat_map(|(then, now)| {
            measures(then).into_iter().zip(measures(now)).filter_map(
                |((name, before, is_more_better, slack), (_, after, ..))| {
                    // A value on one side only, such as the edges of the first find, has nothing
                    // to be worse than. The counts beside it say which way it went.
                    let moved = before.zip(after).map_or(0.0, |(then, now)| now - then);
                    let is_changed = before.is_some() != after.is_some() || moved.abs() > slack;
                    let is_worse = moved.abs() > slack && (moved > 0.0) != is_more_better;
                    is_changed.then_some(Difference {
                        kind: now.kind,
                        name,
                        before,
                        after,
                        is_worse,
                    })
                },
            )
        })
        .collect()
}

fn shown(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_string(), |value| value.to_string())
}

/// The name of a kind, as in the stored report.
pub fn kind_name(kind: Kind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| value.as_str().map(|name| name.replace('_', " ")))
        .unwrap_or_default()
}

/// Writes the report as a Markdown table.
pub fn table(report: &Report) -> String {
    let mut text = String::from(
        "| Case | Found | False regions | New: precision, recall, class | Deleted: precision, recall | \
         Edge error: mean, max (s) | Checks passed | Signalled | False signals | \
         Period error (s) |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for score in &report.scores {
        let signalled = score.signalled.map_or_else(
            || "–".to_string(),
            |count| format!("{count} of {}", score.trials),
        );
        let found = if score.additions == 0 {
            "–".to_string()
        } else {
            format!("{} of {}", score.additions_found, score.additions)
        };
        let _ = writeln!(
            text,
            "| {} | {found} | {} | {}, {}, {} | {}, {} | {}, {} | {} of {} | {signalled} | {} | {} |",
            kind_name(score.kind),
            score.false_regions,
            shown(score.added_precision),
            shown(score.added_recall),
            shown(score.added_classed),
            shown(score.removed_precision),
            shown(score.removed_recall),
            shown(score.edge_error_mean),
            shown(score.edge_error_max),
            score.checked,
            score.trials,
            score.false_signals,
            shown(score.period_error_max),
        );
    }
    text
}

/// Writes one difference as a line.
pub fn line(difference: &Difference) -> String {
    format!(
        "{} {}: {} {} -> {}",
        if difference.is_worse {
            "worse "
        } else {
            "moved "
        },
        kind_name(difference.kind),
        difference.name,
        shown(difference.before),
        shown(difference.after),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(additions_found: usize, edge_error: f64) -> Report {
        let outcome = Outcome {
            additions: 2,
            additions_found,
            edge_errors: vec![edge_error; additions_found],
            is_checked: true,
            is_signalled: Some(true),
            period_error: Some(0.0),
            ..Outcome::default()
        };
        Report {
            trials: 1,
            scores: vec![score(Kind::Insertion, &[outcome])],
        }
    }

    #[test]
    fn the_same_scores_do_not_differ() {
        assert_eq!(differences(&found(2, 1.0), &found(2, 1.1)), []);
    }

    #[test]
    fn fewer_finds_and_larger_errors_are_worse() {
        let moved = differences(&found(2, 1.0), &found(1, 4.0));

        assert_eq!(moved.len(), 3, "{moved:?}");
        assert!(moved.iter().all(|difference| difference.is_worse));
    }

    #[test]
    fn more_finds_and_smaller_errors_are_not_worse() {
        let moved = differences(&found(1, 4.0), &found(2, 1.0));

        assert_eq!(moved.len(), 3, "{moved:?}");
        assert!(moved.iter().all(|difference| !difference.is_worse));
    }

    #[test]
    fn errors_of_a_first_find_are_not_worse_than_none() {
        let moved = differences(&found(0, 0.0), &found(1, 4.0));

        assert!(
            moved.iter().all(|difference| !difference.is_worse),
            "{moved:?}"
        );
    }

    #[test]
    fn a_report_is_read_back_as_it_was_stored() {
        let report = found(1, 4.0);

        let text = serde_json::to_string(&report).unwrap();

        assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), report);
    }

    #[test]
    fn the_table_has_a_row_for_each_kind() {
        let text = table(&found(1, 4.0));

        assert!(
            text.lines()
                .last()
                .unwrap()
                .starts_with("| insertion | 1 of 2 |"),
            "{text}"
        );
        assert!(line(&differences(&found(2, 1.0), &found(1, 1.0))[0]).starts_with("worse"));
    }
}
