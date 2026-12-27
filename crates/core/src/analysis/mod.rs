//! Loop analysis over in-memory series. All pure functions, usable offline (FR-N11).

mod diff;
mod lineage;
mod ncc;
mod period;
mod same_audio;
mod series;
#[cfg(test)]
mod synthetic;
mod tracking;
mod videos;

pub use diff::{
    Diff, DiffConfig, KnownClip, Region, RegionClass, SelfCheck, VersionCycle, compare,
    locate_clip, time_in_cycle,
};
pub use lineage::{Carried, MatchedRegion, Span, Step, carry, latest_occurrence};
pub use ncc::{Correlator, Match, search};
pub use period::{PeriodConfig, PeriodEstimate, estimate_period};
pub use series::{Prepared, Series};
pub use tracking::{
    ChangeBounds, LagRun, RunKind, Signal, TrackConfig, TrackPoint, detect_signals, lag_bounds,
    narrow_change, summarise, track,
};
