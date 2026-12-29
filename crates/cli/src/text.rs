//! Plain-text reports.

use dalsegno_app::analysis::Diff;
use dalsegno_app::doctor::DoctorReport;
use dalsegno_app::offline::{PeriodReport, ScanReport};
use dalsegno_app::probe::ProbeReport;
use dalsegno_app::zone::shown_in;

pub(crate) fn period_text(report: &PeriodReport) -> String {
    match (report.period, report.testable_up_to) {
        (Some(period), _) => format!(
            "period: {period:.1} s\nagreeing references: {}\nmatch at double: {}\n",
            report.agreeing, report.confirmed_by_double
        ),
        (None, Some(limit)) => format!("no period found, testable up to {limit:.0} s\n"),
        (None, None) => "no period found\n".to_string(),
    }
}

pub(crate) fn scan_text(report: &ScanReport) -> String {
    let runs = report.runs.iter().map(|run| {
        let lag = run
            .lag
            .map_or(String::new(), |lag| format!(" lag {lag:.1} s"));
        format!(
            "{:.0}..{:.0} {:?}{lag} ({} points)\n",
            run.start, run.end, run.kind, run.points
        )
    });
    let signals = report
        .signals
        .iter()
        .map(|signal| format!("signal: {signal:?}\n"));
    runs.chain(signals).collect()
}

pub(crate) fn diff_text(report: &Diff) -> String {
    let regions = report.regions.iter().map(|region| {
        let moved = if region.moved { " (moved)" } else { "" };
        format!(
            "{:?}{moved} {:.0}..{:.0} ({:.0} s)\n",
            region.class,
            region.start,
            region.end,
            region.end - region.start
        )
    });
    let checks = report.checks.iter().map(|check| {
        let result = if check.passed { "ok" } else { "REVIEW" };
        format!(
            "{result}: {}: expected {:.1}, measured {:.1}\n",
            check.name, check.expected, check.actual
        )
    });
    let boundaries = report
        .video_boundaries
        .iter()
        .map(|time| format!("video boundary at {time:.1}\n"));
    regions.chain(boundaries).chain(checks).collect()
}

fn or_none(value: Option<&str>) -> &str {
    value.unwrap_or("none")
}

/// The diagnostics, with times in `zone`, which the service names.
pub(crate) fn doctor_text(report: &DoctorReport, zone: &str) -> String {
    let tools = report.tools.iter().map(|tool| {
        format!(
            "{}: {} ({})\n",
            tool.name,
            or_none(tool.path.as_deref()),
            or_none(tool.version.as_deref())
        )
    });
    let switch = report.last_switch.map_or("none".to_string(), |switch| {
        format!(
            "{} to {} at {}, {:?}",
            switch.from,
            switch.to,
            shown_in(i64::try_from(switch.at).unwrap_or(0) * 1000, zone),
            switch.reason
        )
    });
    let resolution = report.resolution.iter().map(|check| {
        format!(
            "resolve over {}: {}\n",
            check.family,
            check.error.as_deref().unwrap_or("ok")
        )
    });
    let family = format!(
        "ipv6 route: {}\nip policy: {:?}\nactive family: {}\nlast switch: {switch}\n\
         request limit: {} per second, {} at once\n",
        report.has_ipv6_route,
        report.policy,
        report.active_family,
        report.limits.requests_per_second,
        report.limits.concurrency
    );
    tools.chain([family]).chain(resolution).collect()
}

pub(crate) fn probe_text(report: &ProbeReport) -> String {
    let format_line = |format: &Option<dalsegno_app::probe::FormatInfo>| {
        format.as_ref().map_or("none".to_string(), |format| {
            let codec = format.vcodec.as_ref().or(format.acodec.as_ref());
            format!(
                "itag {} ({}, {}p)",
                format.itag,
                or_none(codec.map(String::as_str)),
                format.height.unwrap_or(0)
            )
        })
    };
    let summary = format!(
        "title: {}\nshort name: {}\nchannel: {}\nfamily: {}\nhead sq: {}\nfragment length: {}\n\
         audio: {}\nvideo: {}\n",
        report.title,
        report.short_name,
        or_none(report.channel.as_deref()),
        report.family,
        report.head_sq,
        report
            .fragment_seconds
            .map_or("unknown".to_string(), |seconds| format!("{seconds:.3} s")),
        format_line(&report.audio),
        format_line(&report.video),
    );
    let rejected = report
        .rejected
        .iter()
        .map(|rejection| format!("rejected itag {}: {}\n", rejection.itag, rejection.reason));
    std::iter::once(summary).chain(rejected).collect()
}
