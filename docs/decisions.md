# Decisions

Findings from reviewing the original brief, and how each is resolved. Status is
**Accepted** unless marked **Open**. Thresholds introduced here are starting
values, to be replaced by the evaluation harness (FR-N9).

## Corrections to the algorithm

### D-01 Lag tracking must also search below the period

The brief tracks lag over `P − 10 min` to `P + 3 h`. The known change from
38,910.0 s to 37,649.07 s is a drop of 1,261 s, so its lag lies outside that
range and the change would be missed.

**Decision.** Search `[max(P/2, P − 3 h), min(3P/2, P + 3 h)]`, which also keeps lag 0
and `2P` out of range for short periods. If no stable lag appears for 30 consecutive
minutes, widen to the full period range and stay widened until a run stabilises, because
a long insertion can outlast one widened search.

### D-02 Period estimation must reject harmonics

Taking the median of all lags scoring at least 0.9 mixes `P` and `2P` once the
range reaches 24 hours: a period of 11.7 hours has its harmonic at 23.4 hours.

**Decision.** For each reference position, take the smallest lag above threshold.
The median of those is the candidate. A match at `2P` adds confidence but is advisory,
because within `2P` of a change a correct period has no such match.

### D-03 History must cover the longest period

Six reference positions 30 minutes apart, each 600 s, need `P + 2.67 h` of data.
A 24-hour backfill therefore cannot confirm periods above about 21 hours, while
the search range claims 24.

**Decision.** Keep the 24-hour default. If no period is found, extend backfill
in steps to 48 hours, and to 120 hours when the operator asks, before reporting
"no loop detected". Reports state the longest period that was actually testable.

### D-04 Net-zero replacements are invisible to lag tracking

If replaced and replacement sections have equal length, the lag is identical
before and after, and "the lag value changed" never fires.

**Decision.** Track every 30 s instead of every 2 minutes, because a 2-minute step
leaves a 3:31 song with at most two wholly unmatched points. Add an *unmatched run*
signal: four or more consecutive points, non-silent in the reference window, with no
match at any lag in range. This remains robust against the silence problem because
silent reference windows are skipped rather than scored. Sections shorter than about
150 s can still go unnoticed until the harness sets a better threshold. Milestone 3 replaced
counting points with judging the stretch at the known lag, because on real audio the count
missed most replacements, and measured about 90% at 120 s.

### D-05 Silent reference windows are skipped

The brief masks silent positions in the searched series but not a silent
reference window, where normalisation divides by nearly zero.

**Decision.** A reference window with too little variance yields "no data", which
is distinct from "no match". So does a valid reference whose target at `t − P` falls in
a recording gap, otherwise every outage raises a false change one cycle later. Tracking
never treats "no data" as evidence. On the reference stream the rule never fired in 48 hours,
because a 60-second window of real audio is not that flat, so it guards against digital silence
lasting a minute or more. A replacement by such silence goes mostly unnoticed by tracking.

### D-06 Keyframe times come from measurements

The brief says keyframes fall every 5 s from the start of a file, but also that
fragments are not exactly 5 s (stream time drifts by more than ten seconds across
days). The first rule is only an approximation.

**Decision.** Each fragment starts with a keyframe, so keyframe times are the
measured fragment start times. The cut start is selected as a `sq`, and assembly
starts at that fragment, which needs no input seek.

### D-07 Decoding must be stateful and sequential

AAC decoding reset per fragment produces a transient at each boundary, and bins
of 0.1 s do not line up with fragment boundaries. Both break "incremental equals
batch" (FR-N1). Fragments may also arrive out of order during backfill.

**Decision.** Fetching only stores fragments. Feature extraction processes contiguous
runs in `sq` order with one decoder instance per run. Each run keeps its own cursor, so
an open gap neither blocks later audio nor gets skipped for good, and all runs share one
grid anchored to stream time. The decoder resets only at a recorded gap. See
[design/analysis.md](design/analysis.md).

### D-08 Changes are provisional until a cycle closes

The brief prefetches and notifies as soon as a change is seen, yet comparing
versions needs a whole cycle, and the two additions of a single change may be
hours apart in the loop.

**Decision.** A change opens as `provisional`, using regions found so far, which
triggers prefetch and the first notification. When one full cycle has been seen
it becomes `confirmed`, the self-checks run, and a second notification reports the
result. The DVR window of 120 hours against cycles of about 12 hours makes the wait
safe. If a further change arrives first, it extends the open change. If the full cycle turns
out to be the old version, the change is dismissed instead, and the second notification says
there is nothing to export. If the self-checks fail, the change waits for another cycle, unless
that would leave too little of the DVR to export it.

### D-09 Unstable periods are modelled, not forced into a version

The reference stream once spent about 45 hours matching neither period.

**Decision.** A version exists only after one stable cycle. Time between versions
is a transition, held by the single open change, which notifies once.

## Gaps in the data model

### D-10 Times are scoped to a stream

`versions` and `clips` hold stream time without saying which stream, but a program
spans video IDs and every stream restarts its clock.

**Decision.** Add `stream_id` wherever a stream time or `sq` is stored.

### D-11 Features and audio for each version are held

Audio expires after 14 days, but comparing against all past versions with a future
feature set (FR-N6, milestone 7) needs the source audio.

**Decision.** Each version holds one cycle plus 10 minutes either side, because
comparison extends past the seam, of audio and features (about 0.68 GB at the reference
stream's period). Holds are exempt from retention. The envelope outside held ranges may
expire with the audio.

### D-12 Video needs a store and a retention rule

The brief defines audio retention only, while a prefetch is 1–2 GB and a full cycle
about 9 GB.

**Decision.** Replace `audio_store` with one `fragments` table and range-based
`retention_holds`, because a full cycle contains its additions, so one fragment can
have several owners. Audio has a 14-day base retention and video has none: a fragment is
removed only when past base retention and covered by no live hold. A hold outlives its
change or clip by 7 days. Video fetches are refused when free space would fall under a
configured floor, and this raises a notification.

## Scope and architecture

### D-13 Plex confirmation uses the HTTP API

The container has no access to the Plex database or `Plex SQLite` on another host.

**Decision.** Rescan and confirmation use the Plex HTTP API with a token from shared
configuration. Database inspection stays a manual troubleshooting step.

### D-14 New video IDs are registered manually at first

Nothing in the brief says how a replacement stream is discovered, and polling
channels adds yt-dlp calls.

**Decision.** The operator registers the new ID; a matching channel ID prompts a
link to the program. Automatic discovery waits for real need.

### D-15 Format selection is verified, not assumed

"Best available video" could yield AV1 or a format whose fragments do not start
with a keyframe, and the brief's guarantees were measured on VP9. On the audio side,
symphonia's AAC decoder rejects HE-AAC.

**Decision.** At registration, probe a few fragments for keyframe-first, concatenation
and mp4 compatibility. Choose the highest-quality video that passes; otherwise warn
and require a manual choice. Audio must be AAC-LC.

### D-16 Crate layout gains an adapter crate

The brief places fetching in `core` alongside pure logic.

**Decision.** `core` stays free of I/O. A new `io` crate holds yt-dlp, HTTP, ffmpeg and
Plex adapters. See [design/architecture.md](design/architecture.md).

### D-17 CLI keeps one use-case layer

Milestones 1–4 use the CLI directly and milestone 5 turns it into an API client,
which risks a rewrite.

**Decision.** Operations live as use-case functions in `app`. Early CLI commands call
them in process; at milestone 5 the API handlers wrap the same functions and CLI
dispatch switches to HTTP.

### D-18 Web UI uses Svelte

**Decision.** Svelte with Vite, built to static files and embedded with `rust-embed`.
The boundary editor needs real client state, which rules out htmx, and Svelte adds
little runtime weight.

Tooling (2026-11-08): Node LTS and npm only, with a committed `package-lock.json` and no Bun,
so one runtime serves Vite, Vitest and Playwright. A Rust build without `web/dist` still
compiles and serves a page that says the UI is not built, so the crates need no Node; the
image checks that the build is there.

### D-19 Public repository rules

The repository is public.

**Decision.** Public documents do not name the reference stream or channel; they say
"reference stream" and use `Example TV` in examples. Fixtures, media, cookies and the
original Japanese brief stay out of Git. Real fixtures load from a local path set by
`DALSEGNO_FIXTURES`; tests that need them are skipped without it.

### D-20 Web exposure defaults

The brief delegates authentication to a reverse proxy.

**Decision.** Keep that, and add defence in depth: bind to `127.0.0.1` unless configured,
reject state-changing requests whose `Origin` does not match, and validate video IDs and
output names strictly.

### D-21 Fragments are demuxed by our own parser

symphonia's mp4 reader expects a single `moov`, retains every `moof` in memory
(upstream issue #586) and can panic on malformed `trun` boxes (#559, #582, #583). Our
fragments each carry their own header and arrive for days.

**Decision.** A small hand-written reader extracts `tfdt`, sample sizes and the AAC
`AudioSpecificConfig` from each fragment, plus Cluster Timecode for WebM. Raw AAC packets
go straight to symphonia's AAC decoder. ffmpeg stays as a fallback for the offline path.
Spike S2 confirmed this: decoded audio matches ffmpeg at 132 dB SNR.

### D-22 Correlation and offset voting are written in-house

Prior art is a poor fit: ytarchive is a Go full-stream downloader, and is useful only as a
reference for error handling; Chromaprint has coarse offsets; `audiofp` is young. The
problem is same-audio offset matching, which is small with `realfft`.

**Decision.** Implement NCC and offset voting ourselves. Re-evaluate `audiofp` at milestone 7
only if landmark hashing is chosen.

### D-23 The DVR deadline only binds superseded versions

The brief always shows a deadline for exporting a cycle. While a version keeps looping,
though, every section comes round again, so nothing is lost by waiting.

**Decision.** While a version is current, show the rolling window as information. Once it
is superseded, the hard deadline is the **start** of its last complete cycle plus 120 hours,
since the DVR expires oldest-first, minus the estimated fetch time. It is set when the
change opens, and the `DVR deadline` notification fires from it. Anything that appeared
only once, in a transition, is deadlined from when it aired.

### D-24 Editable settings live in the database

The brief puts shared settings in a file, but also offers `PUT /settings` and a settings
screen.

**Decision.** The file and environment hold bootstrap values and secrets: paths, bind
address, cookie file, Plex token, webhook URL. Operational values (rate limits, retention,
thresholds, disk floor) start from there and can be overridden in a `settings` table. The
API rejects any attempt to change a bootstrap key.

Applied (2026-11-20): the operational keys are `concurrency` and `requests_per_second`, the
request budget every stream and job shares, `daily_summary`, and since D-36 `timezone`. A change applies at once, to
the requests that start from then on and to the next look at the schedule, and a null puts a key
back to the value from the file, environment or flags. Other thresholds join the table when
someone needs to change them.

### D-25 Notifications and analysis progress are durable

Hourly analysis and alerts must survive a crash, or the operator silently misses a change
(G2).

**Decision.** Tracking state is stored (`lag_runs`, `analysis_state`). Notifications go to an
outbox written in the same transaction as the state change, unique per kind and subject,
and a dispatcher sends them. Only one provisional change may exist per program.

### D-26 Only origin-wide failures switch IP family

One stream going private must not disturb the others.

**Decision.** The family switches on a bot-check response, or on persistent 403 or empty
responses after a URL refresh for a stream that yt-dlp still resolves. A stream that yt-dlp
reports as unavailable becomes that stream's `error`.

### D-27 Items dropped from the brief

**Decision.** `publish` writes to the mounted library, so rsync and scp are not needed. The
boundary editor replaces ffplay. Both can return if a real setup needs them.

## Notes on the brief

- §4.7 ⑤ checks "new minus deleted". Revivals and known material are inserted too, so the
  check uses inserted minus deleted (FR-N8).
- §4.5 gives "+57 min" for 10/31. That is addition B only. The net period change is
  3,868 s, about 64.5 minutes. Tests use the seconds in the known-answers table.
- The notification in §8.1 is illustrative. Its time does not match the stable range
  in §9.1, so it is not a test oracle.
- Two diagrams in §7 were lost in export. The text fully describes them, and
  [design/architecture.md](design/architecture.md) redraws them.

### D-28 Web UI and notifications are in English

**Decision.** All UI text and notifications are English, with no locale layer. Program-level
values, such as the naming suffix, are data and can be in any language.

### D-29 These documents replace the brief

**Decision.** `docs/` is the single source of truth, and the Japanese brief is retired.
Stream-specific values that must stay out of this public repository are kept with the local
fixtures. References to "the brief" in this file record where a decision came from.

### D-30 Silences between videos locate a change and do not find one

Audio stops between videos, while a quiet scene keeps a noise floor. On the reference stream,
silences of at least 0.1 s at -100 dB recur at every position one cycle later, about 4 minutes
apart, and only 15% of quiet stretches at -50 dB hold one.

**Decision.** Finding a change stays with the envelope, as a replacement of equal length leaves
these silences where they were, and they are absent from flat music. Once a stretch differs, it is
cut at its silences and judged video by video, in comparison and in tracking, so that a change has
the edges of the video that changed. They are read from the envelope, so no audio is decoded again.
Candidates for cutting remain [the export design's](design/export.md) black and silence detection.

### D-31 The edges of a change are not the edges of a piece

A region says what changed, not what belongs together. On the reference stream one stretch of a
change joined four pieces of different origin, and the end a person chose lay 13 minutes before the
end of the stretch. That piece closes on a card in silence, so its sound stops about 18 s before
its end, and the first end candidate, the moment the sound stops, was wrong by that much.

**Decision.** What makes a piece stays a person's call (G3). The tool's job is to offer the boundary
that person wants and let it be checked quickly, so offering it comes before ranking it first:
ends cover both edges of a silence, regions report the video boundaries inside them, and confirmed
boundaries are kept as known answers. An end at a returning sound sits 0.1 s before it, as the next
video has begun by then. A silence running off the end of the examined audio never returned, so it
offers no such end.

**Addition.** Of the first four ends a person confirmed, three had no silence near them and so no
candidate. One was the end of the region to the millisecond and one was 0.06 s into a black, so both
are offered too, after the ends at a silence. The third, the end of a cycle, was set by its period.

### D-32 Production runs a version chosen on purpose

A service that records for days must not change under its operator, and `latest` from every merge
would make a run's results unreadable.

**Decision.** A release is a tag `vX.Y.Z` that matches `Cargo.toml`, and only a release moves
`latest`. Hosts pin a release line such as `0.5`. The minor version follows the milestones: `0.5` is
milestone 5 done, and `1.0` waits for milestone 7 and a settled run. A milestone that ends in a run
of days is first tagged `vX.Y.0-rc.N`, which moves neither `latest` nor the release line, and the
run happens on that, so the release is what was run. A new database schema raises at least the
minor version, as migrations only go forward and an older build refuses a newer database, so going
back over one needs the database as it was. Back it up before such an update.

Merging a pull request that raises the version in `Cargo.toml` is the choice to release it, a
release candidate included: a workflow tags that merge and starts CD, and creates the GitHub release
unless it is a candidate. A merge that leaves the version alone releases nothing. `X.Y.0-rc.0` is
never released: it puts `main` on the way to `X.Y.0` before there is something to run.

Only the pull request for a patch release is prepared by the workflow. Once a merged Renovate update
changes what the image ships, it keeps one open that raises the patch version and lists everything
on `main` since the last release. It offers none while `main` carries the version of a release under
way or a new schema.

### D-33 Live updates come from reading the database

Jobs, streams and changes are written from many places in `app` and `store`, by the runner, the
supervisors and the analysis, and a write that forgot to announce itself would leave a screen
silently stale.

**Decision.** One watcher in `server` reads what the list endpoints show, once a second, and
publishes what differs from its last reading as SSE events whose data is the same object the list
returns. It reads even with no page subscribed, so a page that subscribes and then fetches misses
nothing in between. Events have no history: a page refetches whenever its connection opens, and
when the service tells it that it fell behind a bounded buffer, so a slow page never holds up the
service. Updates arrive within about a second, which suits screens a person watches.

### D-34 One export builds and publishes a clip

Until M6 the CLI cut a range given as `sq` and length with `cut`, and moved the folder with
`publish`, each in process with its own library and Plex options. A draft clip now carries the
cut, and the service holds the library and Plex settings.

**Decision.** `POST /clips/{id}/export` and `dalsegno export <clip>` replace `cut`, `publish` and
the in-process `candidates`. One job builds the folder and, unless publishing is turned off,
moves it into the library and asks Plex; exporting a clip that was only built publishes it. The
draft becomes the exported clip under the same ID only once its folder is built, so a failed build
leaves a draft that can still be reshaped. The library's mode and owner and the Plex section are
bootstrap settings (`DALSEGNO_LIBRARY_MODE`, `DALSEGNO_LIBRARY_OWNER`, `DALSEGNO_PLEX_SECTION`), as
the library and Plex token already were (D-24).

### D-35 Comparison keeps the loudness envelope

The plan for milestone 7 ended with richer features (band energies, chroma, fingerprints) and
sub-second boundaries. Both were meant for faults of the first comparison, most of which segment
alignment and full-history matching have since removed.

**Decision.** Neither is built. On 84 hours of recorded audio, band energies found no error in what
the comparison calls existing or new, and all but one edge were within 0.4 s or inside a silence
([M7 evaluation](reference/m7-evaluation.md#what-richer-features-and-finer-edges-would-bring)).
Richer features would mean decoding everything again, more storage and a migration, and versions
whose audio is gone could never have them. A finer start would not move a cut, as cuts start at
keyframes about 5 s apart.

What stays out of reach is a replacement shorter than about 20 s, and audio that returns in another
edit. Take this up again if a stream has either.

### D-36 One time zone for every time shown

Times were stored in UTC and shown in Japan time, which suits one operator. A browser and a terminal
could each use their own zone, but then a deadline on the screen would differ from the one in a
notification, and from the name the export writes to the library.

**Decision.** The service has one time zone, the operational setting `timezone` (an IANA name such as
`Asia/Tokyo`), which starts from the `TZ` of its environment and is UTC without it. Export names, NFO
dates, notifications, the daily summary's time, the Web UI and the CLI all use it, and each time
carries the zone's abbreviation or offset. The Web UI learns it from the `resync` event, which is sent
again when the setting changes. Changing it changes the names of later exports only. A daily summary
due at a time that a change of clocks skips goes out as long after the change, and one due at a time
that comes twice goes out the first time.

### D-37 What 1.x keeps compatible

After 1.0 an update should not break a running install, but nothing said what counts as breaking.

**Decision.** [Compatibility](compatibility.md) states it for the database, configuration, API, CLI,
exports and image. Additions are free, and a removal needs a major version, except that a
configuration key may go after at least one minor release in which it still works with a warning.
Migrations only go forward, so the way back over one is a backup, not a downgrade. The release notes
announce each deprecation and schema change. A change YouTube forces, or a security fix, may break the
promise, and then says so first.
