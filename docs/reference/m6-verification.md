# M6 verification

Results for the exit criterion in [roadmap.md](../roadmap.md): the flows in the requirements'
section 3 complete using only the UI. The run began on 0.6.0-rc.14 and ended on 0.6.0-rc.17,
against the reference stream in production, from the Web UI alone (D-32).

## Results

| Flow | Result |
| --- | --- |
| 1. Routine: record, analyse, prefetch, notify | Ran on its own throughout; changes were posted, and the change screen opened from a post |
| 2. Export an addition, from the notification to Plex | Done with change 19's new part, clip 5, from the first airing in the DVR to a playing Plex item |
| 3. Export a full cycle | Done with the old version of change 19, clip 7: one period long, from a song boundary, to a playing Plex item |
| 4. Investigate with the CLI | Not part of the UI criterion; the CLI goes through the same API (D-17) |
| Each screen in Safari | Done, including preview playback in the boundary editor |

## Routine

The service has recorded the reference stream since 2026-11-03, through every M6 release
candidate deployed. By 2026-12-12 it had seen 19 changes: 11 confirmed and 8 dismissed after a
whole cycle matched the old version. Each confirmed change was posted to Mattermost, and changes
18 and 19 had their new audio prefetched from the DVR within a minute of being confirmed. Every
analysis and feature job on the jobs screen had succeeded.

On 2026-12-12 the disk filled during the first whole-cycle export (below). Recording went to
`error` while yt-dlp could not write, and came back on its own once the disk was grown, with no
fragment lost.

## Export an addition

Change 19, confirmed on 2026-12-11, reported 66.2 s of the old version replaced by 60.0 s of new
audio. Its first airing was still in the DVR (deadline 2026-12-15 20:32 JST) but not stored, as
the change was confirmed before prefetch covered whole new regions.

1. The change screen opened from the link in the change's Mattermost post. Its bars showed the replaced part on both versions,
   lined up, and the new part said its first airing was still in the DVR.
2. `Make clip` on the suggested addition made clip 5, a draft whose start had snapped to the
   keyframe before the new part.
3. The boundary editor queued the `candidates` job, which fetched the edges from the DVR and made
   both previews and thumbnail sprites in 41.6 s. Both edges were moved by eye and saved: the
   clip runs 72.0 s.
4. The export screen proposed the name from the program's template, the artist and the
   description; the date was empty, as the program has no content date. A poster at 3 s was
   previewed.
5. `Export` ran the export job in 6.5 s and moved the folder into the library.
6. Plex, which scans the library itself, showed the item with its title, director (the artist),
   year, length, description and poster from the NFO, and played it: 1080p VP9 with AAC stereo.

By eye and ear the "new" part is the middle of a longer song that was already in the loop, so
change 19 is most likely a false change of the kind in #91. That does not affect the export flow
it was used for.

## Export a full cycle

The old version of change 19 loops in about 12 hours. The first attempt, clip 6 on rc.14, was
suggested from a point picked by timing, so both edges fell mid-song, and its edges were moved by
eye to 12:03:06, 30 s more than the period. Its export filled the disk during the build and failed
(#100). That run is what #95 and #100 came from.

On rc.17 the attempt was made again:

1. `Make clip` on the suggested whole cycle made clip 7, starting at a song boundary that the
   change which made the old version had found.
2. The boundary editor linked the edges one period apart. Moving the start moved the end with it,
   and saving queued the `candidates` job, which remade both previews and measured the period
   again from the new start: video 43356.325 s, from 12 agreeing edges.
3. The Cycle section and the export screen put the cut at 12:02:36, within 0.01 s of the period,
   so no confirmation was asked for.
4. The export screen proposed the name from the date and minute the version went on air, and the
   description "The whole loop as it ran from … JST, 12:02:36 long."
5. `Export` fetched the fragments not yet stored and built the file in 53 min 24 s, moving the
   folder into the library. Recording carried on throughout, with no fragment lost.
6. Plex showed the item with its title, director, year, a length of 12 h 2 min, the description
   and the stream's thumbnail as its poster, and played it: 1080p VP9 with AAC stereo.

## Safari

Every screen was opened in Safari on macOS: the dashboard with a running job's progress bar, the
stream page and its forms, jobs, settings and diagnostics, change 19 with its version chips, the
boundary editor of clip 5, and the export page of the exported clip. All looked as in Chrome, and
the boundary editor's H.264 previews played, with the seek-bar thumbnails, `Use` and the keys
working.

## Found on the way

The release candidates from rc.9 to rc.14 came from running these flows on the homelab:

| Found | Fix |
| --- | --- |
| A new part whose inside a later change altered could not be placed in the latest cycle | #83, in rc.11 |
| The screens did not share one look | #71, in rc.12 |
| The contact sheet covered only the start of an edge's window, and its frames had no times | #85, in rc.13: thumbnails on the seek bar |
| Notices, narrow version blocks and the silence lane were hard to read | #87, in rc.13 |
| Version chips ran past the card; using a candidate left the playhead behind | #89, in rc.14 |
| The two version bars started at unrelated points of the loop | #90, in rc.14 |

The run itself found these, fixed before the release:

| Found | Fix |
| --- | --- |
| A change's post names the change only in its link, and nothing is posted when an export finishes | #93, in rc.15 |
| An export proposes no date without a content date, a cycle no description; the poster preview runs past the card | #94, in rc.15 |
| An export's progress sits at 5 % through a fetch of hours | #96, in rc.16 |
| A suggested whole cycle starts mid-song, its edges move apart, and a cycle longer than its period passes unnoticed | #95, in rc.17 |
| A failed job's long reason stretched the jobs table | in rc.17, with #95 |
| A whole-cycle export filled the disk, and recording stopped with it | #100, in rc.19 |
| Saving an edge that remakes its preview looked like losing it | #102, in rc.18 |

Plex shows no audio language for an exported clip; tagging it is #97, with no milestone.

Changes 17 and 18 turned out to be one passing slip of about 4 s inside a long part, not two
playlist changes. Telling such a slip from a replacement is #91, in milestone 7.

## Not exercised

- **Asking Plex**: the homelab sets no `DALSEGNO_PLEX_*`, so the service never asked Plex to
  scan or polled for the item; Plex found each file by scanning the library itself. The request
  and the poll run only against the fake Plex of the end-to-end tests.
- **A change whose first airing has left the DVR**: change 15's addition was cut from the latest
  cycle in M6's export work (#76), but not again during this run.
- **Running out of space**: the check before an export and the stop while it runs (#100) came
  after the disk filled; they are covered by tests, not by filling the homelab's disk again.
