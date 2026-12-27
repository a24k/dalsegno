# Roadmap

Each milestone ends with the operator verifying on real data before the next begins.
Work is test-first, with coverage of at least 80% on `core`, `app`, `store` and `io`.
Saved fragments are preferred over live access during development. Test data are the
Python-built envelopes (`env.npy` and others), saved fragments, and cut files already exported
to Plex, all local and loaded through `DALSEGNO_FIXTURES`.

```mermaid
flowchart LR
  M0[M0 Scaffold and spikes] --> M1[M1 Acquisition] --> M2[M2 Features and DB]
  M2 --> M3[M3 Analysis] --> M4[M4 CLI cutting] --> M5[M5 Service] --> M6[M6 Web UI]
  M3 --> M7[M7 Accuracy]
  M6 --> M8[M8 Release readiness]
  M7 --> M8
```

## M0 Scaffold and spikes

Added to the brief's plan, to retire the unverified assumptions cheaply. Results are in
[reference/m0-spikes.md](reference/m0-spikes.md).

- Cargo workspace, lints, `rustfmt`, CI (fmt, clippy, test, coverage).
- `DALSEGNO_FIXTURES` handling (D-19).

| Spike | Question | Outcome if negative |
| --- | --- | --- |
| S1 | What does the origin return for `sq` beyond the head? Is the head fragment complete? | Keep requesting at most head − 1. |
| S2 | Does the hand-written reader plus symphonia's AAC decoder decode saved fragments cleanly across boundaries? | Pipe through ffmpeg in the feature cursor. |
| S3 | Do `tfdt` and Cluster Timecode equal ffprobe `start_time`? | Investigate timescale handling. |
| S4 | Is in-process 2 kHz envelope close to Python's? The Python bins start at the first decoded sample, not on the stream-time grid, so align by offset first. | Accept high correlation instead of equality, and record it. |

**Exit:** spike results recorded in `docs/reference/`, and D-21 confirmed or revised.

## M1 Acquisition

Lease handling, classification, IP family policy, `sq` range fetch and concatenation,
container reader, format detection, `doctor`.

**Exit:** same bytes as the existing `fetch.sh` for one range. Mock-server tests cover 403,
503, empty 200 and expiry. Interrupted fetch resumes.

## M2 Features and database

Migrations, repositories, fragment store, feature runs, envelope, head samples, gaps,
retention holds and sweep.

**Exit:** envelope passes the S4 compatibility check against the Python envelopes. Incremental
equals batch, within the noise generator's last bits after a restart.

## M3 Analysis

NCC, `Series`, period, tracking, change signals, baseline diff, self-checks, manual known
material, offline CLI.

Results are in [reference/m3-verification.md](reference/m3-verification.md).

**Exit:** the known answers are reproduced from the in-process envelope, which is what shows it
is good enough for analysis. Reproducing them from a Python `.npy` alone does not meet this
exit. Synthetic cases also pass for shrinkage (D-01), harmonics (D-02), song-length net-zero
replacement (D-04) and recording gaps (D-05). Unit tests use synthetic signals, a random series
repeating at a known period and the same series with a section inserted, and period
estimation, lag tracking and version comparison must return the known values.

## M4 Cutting from the CLI

`ensure-range`, candidates, seek-bar thumbnails, period refinement, assembly, naming, folder
output, transfer, Plex rescan and confirmation.

Results are in [reference/m4-verification.md](reference/m4-verification.md).

**Exit:** output matches the naming and folder rules and displays correctly in Plex.
Today's manual process is fully replaced.

## M5 Service and API

`serve`, stream supervisors, job runner, rate limiter, prefetch, change lifecycle,
notification outbox, API, Docker image, CLI switched to the API.

Results are in [reference/m5-verification.md](reference/m5-verification.md).

**Exit:** several days running with no holes and no missed change, across a restart.

## M6 Web UI

Dashboard, streams, change detail, boundary editor, export, jobs, settings. Playwright
end-to-end tests for the critical flow.

Results are in [reference/m6-verification.md](reference/m6-verification.md).

**Exit:** the flows in the requirements' section 3 complete using only the UI.

## M7 Analysis accuracy

Evaluation harness first, recording baseline scores. Then, in order: segment alignment, and
known-material masking with full-history matching. Richer features and sub-second boundaries were
planned after them and are left out, as real audio showed too little to gain (D-35).
May run alongside M5 and M6 after M3. The baseline is in
[reference/m7-evaluation.md](reference/m7-evaluation.md). The second step is designed in
[design/history-matching.md](design/history-matching.md).

**Exit:** each replacement beats the recorded baseline, and defaults come from evaluation.

## M8 Release readiness

What v1 needs beyond features: a security review of the whole service and a hardened image,
audited dependencies on both sides, CI that runs only what a change needs, a configurable time
zone, visible disk usage and its trend, a stated compatibility promise, operator documentation,
and a logo. Schema changes wanted before v1, such as a program's audio language, land here too.
Runs after M6, alongside M7.

**Exit:** M7 is done, every M8 issue is closed, and a `v1.0.0-rc.N` runs on the homelab without
trouble before v1.0.0 is tagged.

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| YouTube or yt-dlp changes | Acquisition stops | yt-dlp isolated, automated update path, `error` notification. |
| Bot detection | Stream stalls | Low rate limits, family policy, optional cookies. |
| AAC path mismatch | M2 delayed | S2 and S4 up front, ffmpeg fallback. |
| Analysis accuracy on other streams | False alarms | Human confirmation, self-checks, M7 harness. |
| Format differences in new streams | Cut failures | Probing at registration (D-15). |
| Disk growth | Service failure | Retention, disk floor, visible usage. |
