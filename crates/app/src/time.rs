//! The wall clock.

use dalsegno_store::fragments::HeadSample;
use std::time::{SystemTime, UNIX_EPOCH};

const MILLIS_PER_SECOND: f64 = 1_000.0;

/// Dates a stream time from a head the follower saw, in epoch milliseconds.
pub(crate) fn at_stream_time(sample: &HeadSample, time: f64) -> f64 {
    sample.observed_at as f64 - (sample.head_time - time) * MILLIS_PER_SECOND
}

/// Returns the time in epoch milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}
