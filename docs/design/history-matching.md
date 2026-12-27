# Full history and known material

**Status: built.** This covers the second step of
[M7](../roadmap.md#m7-analysis-accuracy): matching against every past version, and what to do with material that
plays many times in a cycle.

## In short

1. Compare the cycle with the previous version, as now.
2. Search each region that is left as new, and only those, in all of the previous version and then in every
   older one. Audio found there is `known` or `revival`, and the rest stays `new`.
3. Do not mask repeated material. It helps to place the cycle, and segment alignment already copes with it.

A registered clip then only adds what no stored version holds.

## What was missing

- Up to 0.7.0-rc.2 the service compared with the previous version alone, so nothing was ever a `revival`.
- It passed no registered clips to the comparison, so a clip had no effect.
- Up to 0.7.0-rc.2 a recurring video that is put in one more place was reported as `new`, and its video prefetched.
- Up to 0.7.0-rc.1 the first version of a program was never held, and later ones were held without the 10 minutes
  either side that D-11 asks for.

## What the recordings show

Measured on 2026-12-27 with eight versions of the reference stream, A to H from oldest to newest. The programs that
measured this are not in the repository, as their data is not (D-19).

### Much of a cycle plays more than once

A place counts as repeated when at least 165 s of it plays elsewhere in the cycle at one steady distance.

| Version | A | B | C | D | E | F | G | H |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Repeated places | 67 | 65 | 51 | 56 | 53 | 54 | 47 | 42 |
| Share of the cycle | 32% | 29% | 29% | 30% | 26% | 26% | 22% | 20% |
| Most plays of one video | 17 | 13 | 12 | 12 | 13 | 13 | 4 | 6 |

So it is not one recurring video but dozens, most of which play twice. No one would register them all, and masking
them would take a fifth to a third of the evidence away. The most frequent one also lost its place between F and G.

### Giving every version to the comparison is not the answer

`compare` already takes several versions. It lets an older version compete with the previous one everywhere, and
where both hold the same audio the older can win. Comparing E with D, C and A reported 2,951 s as a revival and as
many as deleted, though nothing had changed there. The self-checks passed, as the two errors cancel out.

### Searching only what is left as new is

The prototype compares with the previous version, then searches each new region again with windows of 30 s at steps
of 10 s, accepting a shift that holds for 45 s.

| Compared | New regions | Found in the previous version | Found in older ones | Still new |
| --- | --- | --- | --- | --- |
| C after B | 5, 1,782 s | 1,169 s | 0 of 1 version | 613 s |
| D after C | 1, 728 s | 0 | 0 of 2 versions | 728 s |
| E after D | 3, 4,128 s | 0 | 0 of 3 | 4,128 s |
| G after F | 1, 2,593 s | 0 | 0 of 5 | 2,593 s |
| H after G | 1, 791 s | 0 | 0 of 6 | 791 s |
| F after G, backwards | 7, 1,477 s | 1,477 s | – | 0 s |
| E after G, backwards | 7, 1,478 s | 1,478 s | – | 0 s |
| D after E, backwards | 1, 324 s | 68 s | 324 s | 0 s |

- From D on, no new audio was taken for old, in 6 regions against 2 to 6 older versions each.
- C holds 1,169 s that is new to its place but played elsewhere in B. Today all of it is called new.
- Comparing backwards turns deletions into insertions. All 14 regions after G are one recurring video of 210
  to 212 s, and each was found with its exact length.
- One of the additions of E was thought to be a revival ([measured facts](../reference/measured-facts.md)). It is in
  no version that is still stored, so it stays new.
- The search took 0.4 to 0.6 s for each version and each 1,000 s of new audio, on 4 cores. The comparison before
  it takes 5 to 8 s.

B after A is left out, as nearly the whole playlist was rearranged. No true revival is in these
recordings, so that case rests on the backward rows and needs synthetic cases.

### Another recording of a song

Built as the prototype was, the search took 195 s of an addition of E for a revival from A. It is the same song in another
recording, which is new. Most of its seconds match, as the song has the same beat at the same places.

| Match | Blocks with evidence against it |
| --- | --- |
| 9 of 10 matches between A and B | 0 to 1% |
| The tenth | 3% |
| The song in E, with its place in A | 22% |
| Another such song, in B | 16% |

So a match is refused when more than 10% of its seconds speak against it. With that, every region of D to H in the table
above stays new, and every region of the backward rows is found.

## Design

### Classes

| Class | Rule |
| --- | --- |
| existing | In the previous version, in its order. As now. |
| known | Not in its order, but played somewhere in the previous version, or overlaps a registered clip. |
| revival | In no part of the previous version, but in an older one. |
| new | In none of them. |

All four classes are in the database, the API and the Web UI already, so no migration is needed. `known` gets
wider: today it needs a registered clip. A long copy that is now `existing` but moved keeps its class.

### Steps in `core`

1. `compare` takes the previous version apart from the older ones, and aligns with the previous one only.
2. For each new region of at least 45 s, a second alignment runs over that region alone against one version at a
   time: the previous version, then the older ones from the newest. What a version explains is not searched again.
3. A match shorter than 45 s stays new. New audio beside a match is kept from 10 s on, as taking it for old would
   leave its video out of the prefetch. What is shorter is the blurred edge of the match.
4. A match with more than 10% of its seconds against it stays new.
5. Edges move to silences and checks run as now. `known` and `revival` already count as inserted.

### Steps in `app`

- Read the envelope of each held version of the program, one after another, and only when there is a new region.
  A version is about 1.7 MB, and no more than one older version is in memory at a time.
  A version whose envelope has expired is passed over.
- Look for the registered clips in the closing cycle, and mark an added region that is one for the most part `known`.
- Prefetch the video of `revival` as of `new`, since it may never have been exported. Leave `known` out.
- Hold every version, the first included, with 10 minutes either side (#165, built). Versions held before that stay
  as they are, and can miss a match across their seam.

### What does not change

- Tracking and change signals. A recurring video in one more place is still a change of the playlist.
- An addition in the Web UI. It already joins neighbouring `new`, `revival` and `known` regions, so splitting one
  region does not split what is exported.

## How it is judged

New cases in the evaluation, each 12 times: an older version's video that returns, a recurring video in one more
place, the same directly before an addition, and one inside an addition. Then:

- No existing score is worse, and the four cases give the right class for at least 95% of the length.
- The rows from D to H above stay new to the second, as known-answer tests where the fixtures reach.
- The 14-day replay gives the same signals and the same confirmed change.

## Order of work

1. Hold the first version and the margins. Done first, as audio that has expired cannot be held later.
2. The second search in `core`, with the evaluation cases. Built (#166).
3. Older versions and registered clips in the service. Built (#167).

Steps 2 and 3 are for a release candidate after the one that carries #147.

## Left out

- **Suggesting clips to register.** Step 2 finds what plays in any stored version, so there is little to gain.
- **Naming a `known` region by its clip.** No table holds which clip a region is, so this needs a migration.
- **Merging versions that are the same loop.** False changes left several copies of one version. They cost search
  time and nothing else, as the newest that matches wins.
- **Matching across different encodings or edits.** That needs richer features, which are left out (D-35).
