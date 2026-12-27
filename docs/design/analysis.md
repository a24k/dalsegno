# Analysis

Algorithms in `core`, all pure functions over in-memory series. They read the
10 Hz envelope. Milestone 7 replaces `diff` and `refine`, behind the same interfaces.

## Feature pipeline

Each contiguous run of stored audio has its own cursor in `feature_runs`, consumed in `sq`
order (D-07):

```text
audio fragment -> container reader -> AAC packets -> decoder (one per contiguous run)
  -> mono, 2 kHz -> 200-sample RMS -> log1p -> envelope row
```

- **Grid.** Within a run, sample position counts continuously from the run's anchor, which
  is what makes incremental output equal batch output. A bin is stored with the fragment
  whose processing completed it, which is later than where it starts because the resampler
  looks ahead. `first_bin` places it on the grid, so readers need not care.
- **Drift check.** If the sample position and measured `stream_time` disagree by over
  50 ms, log a warning and start a new run. This also covers the origin skipping time.
- **Restart.** Resume one fragment early, discarding output, to re-prime the decoder. AAC noise
  substitution draws from a generator that the restart cannot restore, so values after a
  restart can differ from an unbroken pass in the last bits. On real fragments, 3 of 1,000
  values differed, by at most 1e-6. An unbroken run equals a batch run exactly.
- **Gaps.** Reset the decoder, drop the partial bin and start a new run on the same grid.
- **Filled gaps.** A fill becomes a run that also recomputes the first fragment after the
  gap, which was decoded without its predecessor, and then merges with the following run.

Resampling uses a windowed-sinc filter rather than reproducing ffmpeg's exactly. The Python
envelopes are a compatibility reference, not a measure of accuracy: the thresholds in
[spike S4](../reference/m0-spikes.md#s4-envelope) catch regressions, and the known answers in
milestone 3 decide whether the envelope is good enough for analysis.

## Series

```rust
pub struct Series {
    pub start_time: f64,
    pub rate: f64,
    pub values: Vec<f32>,
    pub valid: Vec<bool>,
}
```

Analysis loads a `Series` from envelope rows. Holes are explicit. Before correlation,
invalid samples are filled with the local mean, and any window with more than 10%
invalid samples scores `None`.

## NCC

As specified in measured-facts section 4.2: numerator by real FFT, denominators by
cumulative sums in `f64`, with positions where `σ_e(k) ≤ 0.3 σ_r` scored as 0.

The result distinguishes three outcomes (D-05), and consumers must handle all of them:

```rust
pub enum Match { NoData, NoMatch, Lag { lag: f64, score: f32 } }
```

Property tests assert `|ncc| ≤ 1` up to rounding, including on silent input.

## Period estimation

1. Take six 600-second references, 30 minutes apart, ending near the tail.
2. For each, find peaks scoring at least 0.9 in the candidate range.
3. Take the **smallest** peak lag per reference (D-02), then the median.
4. Accept when at least four references agree within 2 s. A match at `2P` is recorded as
   added confidence (D-02).
5. Otherwise return `NoPeriod { testable_up_to }` (D-03).

The range defaults to 30 minutes to 24 hours and, once known, narrows to the tracking range.

## Lag tracking

Every 30 s, a 60-second reference is searched in `[max(P/2, P − 3 h), min(3P/2, P + 3 h)]`
(D-01, D-04). A reference whose target at `t − P` is invalid yields `NoData` (D-05).
Consecutive points with equal lag, within 1 s, form a `LagRun`. A short run with a
different lag on both sides is an `Outlier`, excluded from decisions. Outliers usually
come from known material, and are labelled as such when they overlap a known clip.

The threshold starts at 0.65 (range 0.6–0.7 from the measurements). Runs and the watermark
are persisted in each pass, so a restart loses nothing (D-25).

## Change detection

Evaluated after each tracking pass:

| Signal | Condition | Meaning |
| --- | --- | --- |
| Lag shift | A run of at least 10 minutes settles at `P + Δ`, `Δ` over 5 s. From −5 to −90 s, only once it outlasts a cycle | Net change of Δ. |
| Unmatched run | At least 30 seconds between two runs at one lasting lag that are not the same audio at that lag, a stretch of at least 4 points after a lasting lag that is not, or at least 4 consecutive `NoMatch` points where no lag applies. `NoData` splits a stretch and never counts (D-04, D-05). | New content, including a net-zero replacement. |
| Lost track | No stable run for 30 minutes | Widen the search until a run stabilises (D-01), and treat the interval as a transition (D-09). |

A lasting lag holds for 10 points, longer than repeated material plays. Single points say little,
as a window of flat music can match somewhere by chance, or match poorly where it should. Where the same
lag lasts again, each second between is compared at that lag, as in version comparison, which finds changes
shorter than a window. Until then the stretch is judged as a whole. So is one that ends at another lasting lag: windows
of new music match somewhere by chance, and a change dated from after them would leave new audio in the old cycle. An unmatched stretch that is the same audio one
period earlier never signals either: a pass begins and ends anywhere, and next to repeated material that
leaves too few points for the period's own lag to be the lasting one. Score drops alone never fire.

The stretch between two lags signals unless it plays at the old lag up to some moment and at the new one from there, as
after a slip or a removal. A shift of up to 5 s is a slip of playback and no change: when nothing else signals, the
period follows the new lag. A video that made way for one of nearly the same length moves the lag as little,
and signals by that stretch.

A lag that is 5 to 90 s shorter is a longer skip of playback, or a short video that was removed. For one
cycle the audio is the same for both. Then a skipped stretch plays again and the lag returns, while a removed
video stays away. When all audio around the place played before, the shift therefore signals only once it has
outlasted a cycle, dated from where the stretch was first left out. The return from a skip signals nothing, as
that audio is what played two cycles earlier. New audio at the place signals at once, and so does a shorter
lag beyond 90 s. The wait costs one cycle of the DVR's seven days, and a removal brings nothing new to record.

After any signal, the old and new period comparison at 5 s steps narrows the start and end to within the
window size (±30–60 s).

## Change lifecycle

```mermaid
stateDiagram-v2
  [*] --> provisional: signal
  provisional --> provisional: more regions, or further change
  provisional --> provisional: a check failed, wait a cycle
  provisional --> confirmed: one stable cycle seen, checks passed
  provisional --> dismissed: that cycle is the old version
  confirmed --> dismissed: operator
  provisional --> dismissed: operator
```

A confirmed change has no state for "done". What is left to do follows from its exports: the
dashboard leaves a change out once it is exported or its deadline has passed, and the deadline
notice goes out only while parts that the old version lost are not exported (D-23).

A pass runs hourly as a job, locks the database only to read and to write, and overlaps the last
pass by an hour, as a signal needs the points before it. A settled lag signals from the start of
every pass, so only a new delta or later unmatched audio counts as a later signal. The cycle that
stands for the old version ends 11 minutes before the change, as the first signal of an addition can
come after it began. What follows that cycle is the new version, whose audio must not match itself.

Provisional creation enqueues prefetch, sets the DVR deadline and notifies. Confirmation
creates the version, holds its audio and features, runs diff and self-checks, prefetches the
video of each `new` or `revival` region, and notifies once more (D-08). When that cycle is the old version again (every region `existing` and in
order, every check passed, the period within the check tolerance), the signal was a passing
glitch: the change is dismissed with its comparison kept, no version is made, the old one stays,
and the notification says there is nothing to export. The period that tracking
follows moves only if the last 10 minutes play at another lag within that tolerance. A period measured
across a skip is off by its length, and would signal the true lag in every cycle.

A comparison that fails a check does neither. The regions do not explain the period change, which is no
evidence of a new version, so the change stays open and is compared again a cycle later. A single skip
of playback looks like this: one short cycle, and then the old version again, which dismisses the
change. Waiting must not lose a real change, so once another cycle would leave less than a day of the
DVR the change is confirmed with its failed check shown (D-08).

Each state change commits together with
its outbox row, so a crash can neither lose nor duplicate an alert (D-25).

## Version comparison

The segment alignment of measured-facts section 4.7 (1):

1. Cut the current cycle into 60-second windows at 30-second steps.
2. Search each in the previous version's cycle, extended by one window either side for the seam.
   The period is the one tracking follows, when the version's own is within 5 s of it: a version
   measured across a skip keeps a period that is off by the skip.
3. Every match votes for a `shift = t_new − t_old`, and for the difference of level there, as the
   volume can change. The shifts and levels with at least 3 votes are the candidates. This step
   only says which shifts occur, not where.
4. For each second of the cycle, compare the 5 seconds around it at every candidate, within 0.5 s, because
   bins of two versions differ in phase and a period measures a few tenths off. The evidence
   that both are the same audio is their mean absolute difference, on its own and relative to what
   unrelated audio of the same spread would show. The second part tells flat, loud music apart,
   whose level stays close to any other. Its weights are fitted on recorded audio
   ([M7 evaluation](../reference/m7-evaluation.md#evidence)). Two silences are the same audio.
5. Find the path with the most evidence through the candidates, "matched nowhere" and "no data",
   less a cost for every switch (Viterbi). The cost keeps anything shorter than about 15 seconds
   with the audio around it. Evidence for a match is held to a low limit, so repeated material that matches
   another of its plays a little better stays with the shift around it.
   A shift held for under 5 minutes in all is dropped and the path found again, because repeated
   material that replaces something matches its other plays for as long as it lasts.
   Shifts within 3 s are one region.
6. Search each region that is left and lasts 45 s or more again, by itself: in all of the previous version, then in each
   older one, the newest first. This takes steps 1 to 5 with 30-second windows at 10-second steps, and a shift
   needs to hold for 45 s only. What one version explains is not searched in the next. A match is
   refused when more than 10% of its seconds speak against it, as another recording of the same song matches in most
   places ([history matching](history-matching.md#another-recording-of-a-song)).
7. Move each edge to the middle of a silence within 5 s, where videos change. Elsewhere edges are
   good to about 2 s.
8. Keep the heaviest chain of existing regions that follows the old order without overlapping.
   The rest are copies, such as repeated material placed in front of an addition, and count
   as inserted. Shift changes are taken along this chain.
9. Classify:

| Class | Rule |
| --- | --- |
| existing | Stable match in the previous version. |
| known | Found in the previous version by the second search only, or overlaps a registered known clip. |
| revival | Found in an older version, and nowhere in the previous one. |
| new | No stable match anywhere. |
| deleted | Region of the previous version with no counterpart. |
| no data | Silence or a recording gap between different shifts. Never counted as inserted (D-05). |

A deletion is reported from 20 s on, or from 60 s when nothing was inserted. A skip of playback looks just
like a short deletion, so one is left to the checks, which then fail and have the next cycle decide.

The silences inside new, revival and known regions are reported as video boundaries, as one region can join
several videos (FR-N13, D-31). An edge between two such regions is one already. Silences within 5 s of a region's edge belong to the edge.

The window search and the comparison of each candidate are rayon-parallel, the search with one FFT
plan per thread.

## Self-checks

```rust
pub struct SelfCheck { name: String, expected: f64, actual: f64, tolerance: f64, passed: bool }
```

- Sum of shift changes equals the period change.
- Inserted (new, revival and known regions) minus deleted equals the period change.
- The silences between videos in existing regions recur at the matched shift. At most 10% may be
  missing, and audio with no silences gives no check. Silences come from the level alone, so unlike
  the other two this does not rest on region lengths. It does not find changes (D-30).

Tolerance starts at 5 s (the known example is off by 1 s). Lengths depend on region edges, each
good to about 2 s, so the second check allows at least 3 s per edge. A failure delays confirmation
([above](#change-lifecycle)) and then asks for human review. It never blocks the workflow.

The second check is weaker than it looks. Regions divide each cycle without gaps, so it mostly
restates the first, and on the known example they agree to the tenth of a second. Treat a pass as
a sanity check, not as independent evidence.

## Evaluation (milestone 7)

The harness is built before any algorithm is replaced. Inputs are the known answers and
synthetic cases: volume change, noise, repeated inserts, replacements with deletion,
equal-length replacement, and period shrinkage. Output is a stored report of boundary
error and precision/recall per commit of interest. Replacements proceed in this order:
segment alignment by offset voting, then known-material masking with full-history matching.
Each must improve the report. Richer features and sub-second boundaries are left out (D-35).

[Full history and known material](history-matching.md) is the design of the second of them.

`crates/evaluation` is the harness, and [M7 evaluation](../reference/m7-evaluation.md) holds the
baseline and says how to run it.
