//! How far an export has come, counting only its slow work: the fragments still to fetch and
//! ffmpeg's build, weighted by the time each is expected to take.

/// Expected seconds to fetch one fragment, an estimate from the homelab.
const FETCH_SECONDS_PER_FRAGMENT: f64 = 0.4;
/// Expected seconds of ffmpeg's build for each second of the cut, an estimate from the homelab.
const BUILD_SECONDS_PER_SECOND: f64 = 0.01;

/// The slow work of an export, as it was when the export started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ExportWork {
    /// Fragments missing at the start, on both tracks.
    pub(super) fetch: u64,
    /// The cut's duration, in seconds.
    pub(super) build_seconds: f64,
}

impl ExportWork {
    /// The share of the work done, from 0 to 1, once `fetched` fragments have arrived and
    /// `built_seconds` of the cut are written.
    pub(super) fn fraction(&self, fetched: u64, built_seconds: f64) -> f64 {
        let fetch = self.fetch as f64 * FETCH_SECONDS_PER_FRAGMENT;
        let build = self.build_seconds.max(0.0) * BUILD_SECONDS_PER_SECOND;
        let total = fetch + build;
        if total <= 0.0 {
            return 1.0;
        }
        let done = fetched.min(self.fetch) as f64 * FETCH_SECONDS_PER_FRAGMENT
            + built_seconds.clamp(0.0, self.build_seconds.max(0.0)) * BUILD_SECONDS_PER_SECOND;
        (done / total).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWELVE_HOURS: f64 = 12.0 * 3600.0;

    #[test]
    fn building_alone_moves_the_share_from_nothing_to_all() {
        let work = ExportWork {
            fetch: 0,
            build_seconds: 600.0,
        };

        assert_eq!(work.fraction(0, 0.0), 0.0);
        assert!((work.fraction(0, 300.0) - 0.5).abs() < 1e-9);
        assert_eq!(work.fraction(0, 600.0), 1.0);
    }

    #[test]
    fn halfway_through_a_long_fetch_is_less_than_half() {
        let work = ExportWork {
            fetch: 17_000,
            build_seconds: TWELVE_HOURS,
        };
        let fetch = 17_000.0 * FETCH_SECONDS_PER_FRAGMENT;
        let build = TWELVE_HOURS * BUILD_SECONDS_PER_SECOND;

        let half = work.fraction(8_500, 0.0);

        assert!((half - fetch / 2.0 / (fetch + build)).abs() < 1e-9);
        assert!(half > 0.4 && half < 0.5);
        assert!((work.fraction(17_000, TWELVE_HOURS) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_to_do_is_done() {
        let work = ExportWork {
            fetch: 0,
            build_seconds: 0.0,
        };

        assert_eq!(work.fraction(0, 0.0), 1.0);
    }

    #[test]
    fn the_share_never_falls_as_the_work_grows() {
        let work = ExportWork {
            fetch: 100,
            build_seconds: 600.0,
        };
        let mut last = 0.0;

        for step in 0..=120 {
            let fetched = (step as u64).min(100) * 2;
            let share = work.fraction(fetched, step as f64 * 10.0);
            assert!(share >= last, "{share} < {last}");
            assert!(share <= 1.0);
            last = share;
        }
    }
}
