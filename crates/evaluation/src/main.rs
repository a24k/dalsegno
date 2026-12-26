//! Scores the loop analysis on synthetic cycles with known answers (milestone 7).
//!
//! `docs/reference/m7-evaluation.md` records the results and says how to run it.

mod audio;
mod cases;
mod report;
mod trial;

use anyhow::{Context, bail};
use cases::Kind;
use clap::Parser;
use report::{Report, differences, evaluate, kind_name, line, table};
use std::fs;
use std::path::PathBuf;

/// Scores the loop analysis on synthetic cycles with known answers.
#[derive(Debug, Parser)]
struct Arguments {
    /// Cases of each kind.
    #[arg(long, default_value_t = 12)]
    trials: usize,
    /// Only the cases whose name contains this, such as `slip`.
    #[arg(long, default_value = "")]
    only: String,
    /// Stored report to compare with. Any score worse than there is a failure.
    #[arg(long)]
    against: Option<PathBuf>,
    /// Where to store this report, as JSON.
    #[arg(long)]
    output: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let kinds: Vec<Kind> = Kind::ALL
        .into_iter()
        .filter(|kind| kind_name(*kind).contains(&arguments.only))
        .collect();
    let report = evaluate(&kinds, arguments.trials);
    print!("{}", table(&report));
    if let Some(path) = &arguments.output {
        fs::write(path, serde_json::to_string_pretty(&report)? + "\n")
            .with_context(|| format!("writing {}", path.display()))?;
    }
    let Some(path) = &arguments.against else {
        return Ok(());
    };
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let stored: Report = serde_json::from_str(&text)?;
    if stored.trials != report.trials {
        bail!(
            "the stored report has {} trials of each kind",
            stored.trials
        );
    }
    let moved = differences(&stored, &report);
    println!();
    moved
        .iter()
        .for_each(|difference| println!("{}", line(difference)));
    let worse = moved
        .iter()
        .filter(|difference| difference.is_worse)
        .count();
    if worse > 0 {
        bail!("{worse} scores are worse than in {}", path.display());
    }
    println!("No score is worse than in {}.", path.display());
    Ok(())
}
