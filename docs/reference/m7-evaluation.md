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
- **Equal length** cases replace the middle 60 or 90 s of a video, or a whole one.

**Found** counts new stretches reported over at least half their length. **False signals** are those
raised where nothing changed.

## Baseline

Measured on 2026-12-26 at 0.6.2. The figures are in [m7-baseline.json](m7-baseline.json).

| Case | Found | False regions | New: precision, recall | Deleted: precision, recall | Edge error: mean, max (s) | Checks passed | Signalled | False signals | Period error (s) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| unchanged | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged louder | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged noisy | – | 0 | –, – | 0, – | –, – | 4 of 12 | – | 0 | 0 |
| slip | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 12 | 0 |
| slip back | – | 0 | –, – | –, – | –, – | 12 of 12 | – | 12 | 0 |
| slip in flat | – | 12 | 0, – | 0, – | –, – | 4 of 12 | – | 12 | 0 |
| long slip | – | 0 | –, – | –, – | –, – | 0 of 12 | – | 12 | 0 |
| insertion | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion louder | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion noisy | 12 of 12 | 0 | 0.995, 0.995 | 0, – | 1, 1 | 4 of 12 | 12 of 12 | 0 | 0 |
| insertion of three | 12 of 12 | 0 | 0.998, 0.998 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| repeated insertion | 36 of 36 | 0 | 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| copied video | 12 of 12 | 0 | 0.995, 0.995 | –, – | 1, 1.2 | 12 of 12 | 12 of 12 | 0 | 0 |
| replacement | 12 of 12 | 0 | 0.995, 0.995 | 0.998, 0.998 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| equal length 60 | 6 of 12 | 0 | 0.617, 0.499 | 0.617, 0.499 | 18.6, 40.2 | 12 of 12 | 2 of 12 | 0 | 0 |
| equal length 90 | 8 of 12 | 0 | 0.735, 0.662 | 0.735, 0.662 | 16.4, 34.5 | 12 of 12 | 6 of 12 | 0 | 0 |
| equal length video | 8 of 12 | 0 | 0.99, 0.686 | 0.99, 0.686 | 1, 1 | 12 of 12 | 10 of 12 | 0 | 0 |
| shrinkage | – | 0 | –, – | 0.96, 0.96 | –, – | 12 of 12 | 12 of 12 | 0 | 0 |

What stands out:

- Every slip raises a signal. In a flat, noisy video the comparison also calls the audio around it new,
  as in #91. Elsewhere it does not.
- Noise makes deletions appear in cycles that lost nothing, and fails the self-checks.
- Equal-length replacements are the ones missed, and the shorter the more. All other additions are found.
- A minute or more of edge error never occurs, and the 1 s that remains elsewhere is the silence after a
  video, where either side is right.

## Not covered

- Real audio. Synthetic audio has passed where real audio failed before
  ([M3 verification](m3-verification.md#replacements)), so a replacement also has to hold the known answers in
  `crates/core/tests/known_answers.rs`, which need the fixtures.
- What the service decides from a comparison: confirming, dismissing or waiting (#63, #64).
