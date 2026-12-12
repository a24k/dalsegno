# M6 verification

Results for the exit criterion in [roadmap.md](../roadmap.md): the flows in the requirements'
section 3 complete using only the UI. The run was on 0.6.0-rc.14, against the reference stream in
production, from the Web UI alone (D-32).

<!-- DRAFT: the figures below are filled in from the run. -->

## Results

| Flow | Result |
| --- | --- |
| 1. Routine: record, analyse, prefetch, notify | TODO |
| 2. Export an addition, from the notification to Plex | Done with change 19's new part, clip 5, from the first airing in the DVR to a playing Plex item |
| 3. Export a full cycle | TODO |
| 4. Investigate with the CLI | Not part of the UI criterion; the CLI goes through the same API (D-17) |
| Each screen in Safari | Done, including preview playback in the boundary editor |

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

TODO: the cycle, the export job's time, the file's size and length, and what Plex showed.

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

The run itself found these, filed for M6 before the release:

| Found | Issue |
| --- | --- |
| A change's post names the change only in its link, and nothing is posted when an export finishes | #93 |
| An export proposes no date without a content date, a cycle no description; the poster preview runs past the card; Plex shows no audio language | #94 |
| A suggested whole cycle starts mid-song, its edges move apart, and a cycle longer than its period passes unnoticed | #95 |
| An export's progress sits at 5 % through a fetch of hours | #96 |

Changes 17 and 18 turned out to be one passing slip of about 4 s inside a long part, not two
playlist changes. Telling such a slip from a replacement is #91, in milestone 7.

## Not exercised

TODO: say plainly what could not be run, and why. Plex is not asked by the service on the
homelab (no `DALSEGNO_PLEX_*`); it finds the files by scanning the library.
