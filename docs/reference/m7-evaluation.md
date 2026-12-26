# M7 evaluation

What the analysis scores on synthetic cycles whose changes are known exactly, which is what a
replacement has to beat ([roadmap.md](../roadmap.md)). `crates/evaluation` measures it.

## Running it

```sh
cargo run --release --package dalsegno-evaluation -- --against docs/reference/m7-baseline.json
```

This takes a minute or two, prints the table below and every score that moved, and fails when one is
worse. `--only slip` runs the cases with that in their name. A change that improves the analysis stores
its scores with `--output docs/reference/m7-baseline.json` and updates the table. CI does not run it.

## Cases

A cycle is 36 videos of 90 to 330 s with 2 s of silence after each, about two hours. One video in six is
flat. The old version plays twice and then the new one four times, each play recorded with noise of its
own, and the analysis reads them as a pass of the service does. Each kind of case runs 12 times.

- **Louder** is 3 dB up. **Noisy** is noise that the level of a flat video barely rises above.
- A **slip** skips 4.1 s of playback inside a video, and **slip back** is the return from one. A **long
  slip** skips 44.2 s. Both were seen on the reference stream (#49, #91), and neither is a change.
- **Equal length** cases replace the middle 60 or 90 s of a video, or a whole one. **Near length** replaces a
  whole one by a video 3 s longer.

**Found** counts new stretches reported over at least half their length. **False signals** are those
raised where nothing changed.

## Scores now

Measured on 2026-12-27. The figures are in [m7-baseline.json](m7-baseline.json).

| Case | Found | False regions | New: precision, recall | Deleted: precision, recall | Edge error: mean, max (s) | Checks passed | Signalled | False signals | Period error (s) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| unchanged | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged louder | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged noisy | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip back | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip in flat | – | 12 | 0, – | 0, – | –, – | 12 of 12 | – | 0 | 0 |
| long slip | – | 0 | –, – | –, – | –, – | 0 of 12 | – | 12 | 0 |
| insertion | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion louder | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion noisy | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion of three | 12 of 12 | 0 | 0.998, 0.998 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| repeated insertion | 36 of 36 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| copied video | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1.2 | 12 of 12 | 12 of 12 | 0 | 0 |
| replacement | 12 of 12 | 0 | 0.995, 0.995 | 0.998, 0.998 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| equal length 60 | 8 of 12 | 0 | 0.64, 0.666 | 0.571, 0.499 | 16.9, 40.2 | 10 of 12 | 2 of 12 | 0 | 0 |
| equal length 90 | 11 of 12 | 0 | 0.755, 0.912 | 0.755, 0.912 | 14.8, 34.5 | 12 of 12 | 6 of 12 | 0 | 0 |
| equal length video | 12 of 12 | 0 | 0.989, 1 | 0.989, 1 | 1, 1 | 12 of 12 | 10 of 12 | 0 | 0 |
| near length video | 12 of 12 | 0 | 0.989, 1 | 0.989, 1 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| shrinkage | – | 0 | –, – | 0.998, 0.998 | –, – | 12 of 12 | 12 of 12 | 0 | 0 |

What stands out:

- A long slip still raises a signal, and a slip of up to 5 s no longer does. In a flat, noisy video the
  comparison also calls the audio around a slip new, as in #91. Elsewhere it does not.
- Replacements of 60 s and 90 s are still missed at times, and the shorter the more. Tracking misses more
  of them than comparison does.
- Noise no longer makes deletions appear in cycles that lost nothing. They came from the ends of the
  cycle, which were moved inwards as if they were edges.
- Everything else is found, with edges within about 1 s, which is the silence after a video, where either
  side is right.

## What each change brought

Found of 12, before and after:

| Change | Copied video | Equal length 60 s | 90 s | Whole video |
| --- | --- | --- | --- | --- |
| Baseline, at 0.6.2 | 4 | 4 | 6 | 3 |
| Comparison stays inside the old cycle | 12 | 8 | 11 | 12 |

The first change made one score worse: at 60 s the self-checks pass in 10 trials instead of 12. Two
replacements that went unseen before, and so left nothing to check, are now found without their deletion.

## Replay of real audio

On 2026-12-27 the hourly passes were replayed over 14 days of the reference stream's stored envelope, from
an empty database. One change in it is known to be real: its 598 s of new audio match nothing in the 13
hours before at any steady distance. The other confirmed changes hold audio that matches one cycle earlier.

| Version | Signals | Confirmed | Of those real |
| --- | --- | --- | --- |
| 0.6.2 | 7 | 6 | 1 |
| Comparison stays inside the old cycle | 7 | 6 | 1 |
| A failed check waits a cycle | 6 | 5 | 1 |
| The ends of a cycle are judged, and a drifted period is corrected | 6 | 2 | 1 |
| Audio that played one period earlier and slips of up to 5 s signal nothing | 2 | 2 | 1 |
| The old cycle is read at the period tracking follows | 2 | 1 | 1 |

The false signal that is left is a skip of 46.6 s, which is dismissed two cycles later. The replay is not in the
repository, as its data is not (D-19).

## Not covered

- Real audio, apart from the replay above. Synthetic audio has passed where real audio failed before
  ([M3 verification](m3-verification.md#replacements)), so a replacement also has to hold the known answers in
  `crates/core/tests/known_answers.rs`, which need the fixtures.
- What the service decides from a comparison: confirming, dismissing or waiting (#63, #64).
