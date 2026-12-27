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
- **Long insertion alike** adds four videos, 852 s, each of which rises and falls like an old one for 130 s.
- A **returning video** played in the version before the old one. A **recurring video** plays three times in the
  old version and once more in the new one, alone, right **before new** audio, or **inside** it.

**Found** counts new stretches reported over at least half their length. **Class** is the share of them reported as
what they are: new, known (or moved) or a revival. **False signals** are those raised where nothing changed. A
lag that was signalled and comes back after repeated material is no other signal, as in the service.

## Scores now

Measured on 2026-12-27. The figures are in [m7-baseline.json](m7-baseline.json).

| Case | Found | False regions | New: precision, recall, class | Deleted: precision, recall | Edge error: mean, max (s) | Checks passed | Signalled | False signals | Period error (s) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| unchanged | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged louder | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| unchanged noisy | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip back | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| slip in flat | – | 0 | –, –, – | –, – | –, – | 12 of 12 | – | 0 | 0 |
| long slip | – | 0 | –, –, – | –, – | –, – | 0 of 12 | – | 0 | 0 |
| insertion | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion louder | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion noisy | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| insertion of three | 12 of 12 | 0 | 0.998, 0.998, 0.998 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| long insertion alike | 12 of 12 | 0 | 0.999, 0.999, 0.999 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| repeated insertion | 36 of 36 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| copied video | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| returning video | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| recurring video | 12 of 12 | 0 | 0.995, 0.995, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| recurring before new | 24 of 24 | 0 | 0.998, 0.998, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| recurring inside new | 36 of 36 | 0 | 0.998, 0.998, 0.995 | –, – | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| replacement | 12 of 12 | 0 | 0.995, 0.995, 0.995 | 0.998, 0.998 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| equal length 60 | 12 of 12 | 0 | 0.992, 0.987, 0.987 | 0.992, 0.987 | 0.6, 2 | 12 of 12 | 12 of 12 | 0 | 0 |
| equal length 90 | 12 of 12 | 0 | 0.992, 0.992, 0.992 | 0.992, 0.992 | 0.7, 2 | 12 of 12 | 12 of 12 | 0 | 0 |
| equal length video | 12 of 12 | 0 | 0.989, 1, 1 | 0.989, 1 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| near length video | 12 of 12 | 0 | 0.989, 1, 1 | 0.989, 1 | 1, 1 | 12 of 12 | 12 of 12 | 0 | 0 |
| shrinkage | – | 0 | –, –, – | 0.998, 0.998 | –, – | 12 of 12 | 12 of 12 | 0 | 0 |

What stands out:

- No slip raises a signal, long or short. A long one still fails the checks of a comparison, as it should.
- Comparison finds every replacement, and tracking raises a signal for each.
- Noise no longer makes deletions appear in cycles that lost nothing. They came from the ends of the
  cycle, which were moved inwards as if they were edges.
- Edges are within about 2 s, mostly 1 s, which is the silence after a video, where either
  side is right.

## What each change brought

Found of 12:

| Change | Copied video | Equal length 60 s | 90 s | Whole video |
| --- | --- | --- | --- | --- |
| Baseline, at 0.6.2 | 4 | 4 | 6 | 3 |
| Comparison stays inside the old cycle | 12 | 8 | 11 | 12 |
| Segment alignment | 12 | 12 | 12 | 12 |

The second search gives added audio its class. The share of it that was right:

| Change | Copied video | Returning video | Recurring video | Before new | Inside new |
| --- | --- | --- | --- | --- | --- |
| Segment alignment | 0.144 | 0 | 0 | 0.498 | 0.665 |
| New regions are searched in every version | 0.995 | 0.995 | 0.995 | 0.995 | 0.995 |

Before, a video next to new audio was also joined to it, with edges up to 427 s off.

A long addition was dated from the end of its last chance match, and so could lose its beginning to the old cycle. New
audio before a lag that moved is now judged as a whole. The edges of `long insertion alike` go from 103 s off
on average, 202 s at most, to 1 s, and the share of it that is found from 0.879 to 0.999.

Segment alignment also brings the edges of 60 s and 90 s replacements from a mean of 15 to 17 s off to under
1 s, and finds nothing new around a slip in flat audio. No score is worse.

Tracking raised a signal for 2 of 12 replacements of 60 s, 6 of 12 of 90 s and 10 of 12 of a whole video. Since it
compares each second between two runs at one lag, it signals all of them, and nothing new elsewhere.

Staying inside the old cycle made one score worse: at 60 s the self-checks passed in 10 trials instead of 12. Two
replacements that went unseen before, and so left nothing to check, were found without their deletion.
Alignment places both.

## Evidence

How alike two 5-second blocks are is weighed by a logistic fit on the reference stream: 6,720 blocks of unchanged
audio one cycle apart, and 26,880 blocks at random distances. The log odds are
`16.9 − 37.5 r − 6.2 ln d`. Here `d` is the mean absolute difference, and `r` is `d` relative to what
unrelated audio of the same spread and level would show.

| Percentile of the log odds | 0.1 | 1 | 5 | 50 | 95 | 99 | 99.9 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Same audio | −0.8 | 2.5 | 6.1 | 27.3 | 40.1 | 41.0 | 41.3 |
| Other audio | −43.6 | −41.1 | −38.6 | −21.7 | −6.8 | −2.9 | 1.9 |

Flat audio is the hardest to know again, and is no exception: over 20 seconds, 99% of it correlates with its last
play at 0.53 or more once the bins are lined up.

## Replay of real audio

On 2026-12-27 the hourly passes were replayed over 14 days of the reference stream's stored envelope, from
an empty database. One change in it is known to be real: most of its new audio matches nothing in the 13
hours before at any steady distance. The other confirmed changes hold audio that matches one cycle earlier.

| Version | Signals | Confirmed | Of those real |
| --- | --- | --- | --- |
| 0.6.2 | 7 | 6 | 1 |
| Comparison stays inside the old cycle | 7 | 6 | 1 |
| A failed check waits a cycle | 6 | 5 | 1 |
| The ends of a cycle are judged, and a drifted period is corrected | 6 | 2 | 1 |
| Audio that played one period earlier and slips of up to 5 s signal nothing | 2 | 2 | 1 |
| The old cycle is read at the period tracking follows | 2 | 1 | 1 |
| Segment alignment | 2 | 1 | 1 |
| Each second between two runs at one lag is compared | 2 | 1 | 1 |
| A lag up to 90 s shorter waits a cycle before it signals | 1 | 1 | 1 |
| New regions are searched in every version | 1 | 1 | 1 |
| A long addition is dated from its start | 1 | 1 | 1 |

Segment alignment also explains the real change in full: 786.0 s of new audio and nothing deleted, where the period
grew by 786.5 s. Before, it was 598 s of new audio, a revival cut into pieces, and a deletion that never happened.

It placed that audio 131 s late, though, as the change was dated 805 s late and its beginning lay in the old cycle. Dated
from its start, the region is within 2 s of the one that production reported, whose passes saw the addition while it
played: 791 s of new audio and nothing deleted.

The last false signal was a skip of 46.6 s, which was dismissed two cycles later. The replay is not in the
repository, as its data is not (D-19).

## Skips in real audio

The stored lags of 54 days hold four skips of 44 to 63 s. Each time the lag returned one cycle later. No short
video was removed in that time, so removals were made: three cycles of real audio, with a stretch left out of one
cycle for a skip, or of every cycle from there on for a removal. For a replacement, other audio takes the place of
audio that is longer by the length in the table. Each has 8 places.

| Length | Skips that signal nothing | Removals signalled a cycle later | Replacements signalled at once |
| --- | --- | --- | --- |
| 20 s | 8 of 8 | 8 of 8 | 8 of 8 |
| 45 s | 8 of 8 | 8 of 8 | 8 of 8 |
| 62 s | 8 of 8 | 8 of 8 | 8 of 8 |
| 85 s | 8 of 8 | 8 of 8 | 8 of 8 |

## Replacements in real audio

As in [M3 verification](m3-verification.md#replacements), real audio is overwritten with other real audio of the same
length, at 45 to 48 places in one cycle. The known-answer tests hold every row to 95%.

| Length | Found by comparison, M3 | Now | Signalled by tracking, M3 | Now |
| --- | --- | --- | --- | --- |
| 45 s | 31 of 48 | 48 of 48 | – | 48 of 48 |
| 60 s | 39 of 48 | 48 of 48 | 24 of 48 | 48 of 48 |
| 90 s | 45 of 48 | 48 of 48 | – | – |
| 120 s | 46 of 48 | 48 of 48 | 45 of 48 | 48 of 48 |
| 211 s | 46 of 47 | 47 of 47 | 47 of 47 | 47 of 47 |

No trial gave a false region or a false signal.

## What richer features and finer edges would bring

Measured on 2026-12-27 on 84 hours of recorded audio, before deciding on the last two steps of M7 (D-35).
The audio was decoded to 16 mel bands between 60 Hz and 3.8 kHz, 10 times a second, and these judged
what the comparison says of the 10/26 and 10/31 versions. The programs are not in the repository,
as their data is not (D-19).

| Region | Checked | Wrong |
| --- | --- | --- |
| existing | 7,567 blocks of 10 s, against the place each was matched to | 0 |
| new | 161 windows of 10 s, against 36 hours of older audio | 0 |

Four of the blocks were a little over the limit. They differ evenly over all bands, between matching
audio, and count as the same.

Bands do tell audio apart better. With 1% of the same audio refused, 14% of random blocks of 5 s pass on
loudness and 0.2% on bands, by mean difference alone. What that could improve is a short replacement. These are
pieces of real audio put at random places:

| Length | 12 s | 15 s | 20 s | 30 s |
| --- | --- | --- | --- | --- |
| Found | 0 of 47 | 27 of 47 | 43 of 47 | 47 of 47 |

Of the eight edges of the additions, five are within 0.4 s of where the bands begin to differ. Two are 1.1 and 1.5 s
off inside a silence, where either side is right, and one is 2.0 s off. The edges of the pieces above, which
are at no silence, are off by a median of 1.1 to 1.7 s.

## Not covered

- Real audio, apart from the replay above. Synthetic audio has passed where real audio failed before
  ([M3 verification](m3-verification.md#replacements)), so a replacement also has to hold the known answers in
  `crates/core/tests/known_answers.rs`, which need the fixtures.
- What the service decides from a comparison: confirming, dismissing or waiting (#63, #64).
