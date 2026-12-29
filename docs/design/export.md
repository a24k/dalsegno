# Boundaries and export

Parameters and observed pitfalls are in
[measured-facts.md](../reference/measured-facts.md). Everything here runs through
`io::ffmpeg` with argument vectors.

## Candidates

For a region `[a, b]`:

1. Assemble the video and audio fragments covering `a ± 20 s` and `b ± 20 s` into work files.
2. Run black and silence detection with the fine parameters; if nothing is found, relax
   as measured (`-35dB`, `0.15`).
3. Score candidates: black plus silence overlap first, then either alone, marked as
   weak since those are often part of a song.
4. Attach the keyframes from `fragments` (D-06). Start candidates are the keyframes
   inside or just before an overlap. End candidates are `silence_start` positions, and
   just before each `silence_end`, for a piece that closes in silence (D-31). Pieces can also
   meet with no silence between them, so two more kinds follow, in this order: the end of a
   region the clip can have been chosen from, on either bar of its change or in a later airing,
   and both edges of each black with no silence, marked as weak. The later edge of a black sits
   0.01 s before the first frame that is not black.
5. If known material directly precedes the region, favour the start candidates at its end.
6. The `candidates` job writes, for each edge of a draft clip, the report, an H.264 preview
   and the thumbnail sprite, at low priority. The edge is redone when it moves more than 15 s from where it was examined.

Detection results are cached per region and shown as seek-bar marks. The tool never picks
one on its own (G3).

## Full cycle

1. Boundary candidates come from the version's anchor.
2. Detect black at the boundary and one cycle later. Equal differences across matching
   pairs give `period_video`, shown beside the audio estimate.
3. The operator selects a keyframe at or before the boundary.
4. Check that the cut lies within the version's `on_air_from_time` to `on_air_until_time`
   (FR-E5). A miss blocks export until the operator overrides it.
5. Run `ensure-range` for the cut's video and audio (FR-E13).

## Export job

A clip is exported from its draft by one `export` job (ffmpeg class), which the Web UI and
`dalsegno export` queue through `POST /clips/{id}/export`:

1. Work the draft out into a cut: the stored audio fragment holding its start gives the keyframe
   and `sq_first`, and the length runs from there to its end. An addition, a cycle of its
   program's first version, and any other cycle take the three kinds of name below.
2. Render the name, or check the one given, and propose the tags (FR-E7, FR-E8). The name is
   refused when another clip has it, and a cycle outside its version's air time is refused unless
   overridden (FR-E5).
3. Hold the cut's fragments on both tracks under the draft's ID, then fetch what is missing.
4. Assemble and verify as below, in the work area.
5. Turn the draft into an exported clip, in one transaction with both confirmed boundaries and the
   candidates reports shown for them (FR-E14).
6. With `publish`, transfer and ask Plex as below. Without it, the folder waits in the work area,
   and a later export of the clip only publishes it.

Recording must never wait on an export, so 10 GiB stay free for it. Before the job is queued, the
fragments still to fetch (the average stored size of each track for each missing one) and twice
the range's size for the build (the joined files and the mp4) are compared with the free space of
the fragment store and the work area, together when they share a filesystem. Short of that plus the
reserve, the export is refused (`no_space`). A running export reads the free space every 10 s and
stops, ffmpeg with it, when either directory falls under the reserve. A build that fails for any
reason removes the clip's work directory, never the stored fragments; a built clip waiting to be
published keeps its folder.

The job records its progress after each step. A failure before step 5 leaves the draft as it was,
so the operator can move its edges and export again.

An addition's poster is chosen by its seconds from the start. `GET /clips/{id}/poster` shows that
frame from the one stored video fragment holding it, so choosing never fetches.

## Assembly

```text
sq_first = fragment whose start is the chosen keyframe
sq_last  = fragment containing start + duration
```

Fragments are concatenated byte-for-byte, per track, from `sq_first`. Video and audio then
start within a millisecond of each other, and no input `-ss` is needed (D-06).

```text
ffmpeg -i video -i audio -map 0:v -map 1:a -c copy -t <duration> \
  -movflags +faststart -metadata title=... -metadata artist=... \
  -metadata date=... -metadata description=... \
  [-metadata:s:a:0 language=<code>] <work>/<name>.mp4
```

The language is the program's `audio_language`, left out when it has none. It goes into the audio
track only: Plex's NFO agent reads no language from the `.nfo`.

The `unknown-length element` warning from concatenated WebM is expected and filtered.
Other ffmpeg errors fail the job with the tail of stderr attached.

Verification before transfer: ffprobe confirms the duration within one frame, both
streams present, and the codecs unchanged.

## Naming

`core::naming` renders the program's template and validates the result (see
[Security](architecture.md#security)).

Datetimes come from stream time through the latest `head_samples` row, in the service's time zone (D-36).

| Kind | Default | Datetime |
| --- | --- | --- |
| First cycle | `<name> <YYYYMMDD> (<year>)` | Date acquired |
| Cycle | `<name> <YYYYMMDD-HHMM> (<year>)` | Moment the playlist switched |
| Addition | `<name> <YYYYMMDD-HHMM> <suffix> (<year>)` | When the new part began in the observed cycle |

The suffix is program-level and defaults to 追加分.

## Folder

The container is mp4 rather than mkv because Plex does not read embedded metadata from mkv.

```text
<name>/
├── <name>.mp4
├── <name>.jpg           poster
├── <name>-fanart.jpg    copy of the poster
├── <name>.info.json     sanitised, not read by Plex
└── <name>.nfo           Kodi movie NFO, read by Plex's NFO agent
```

- Cycle poster: yt-dlp thumbnail, converted to jpg.
- Addition poster: one frame, default 60–120 s from the start, selectable in the UI.
- `info.json`: built from an allowlist, so unknown new yt-dlp keys cannot leak.
- `.nfo`: Plex reads the mp4's tags only when it first adds the item, so the library uses the
  NFO agent. `title` is the `title` tag, `sorttitle` is `<premiered> <title>`, `premiered` and
  `year` are the date, in the same zone, of the moment the name refers to, `plot` is the `description` tag,
  `director` the `artist` tag, `runtime` the length in whole minutes (at least 1), and
  `uniqueid` (`type="dalsegno"`) is `<video id>-<first fragment>`. Empty values are left out.

## Transfer

Plex reads embedded metadata only when first adding an item, and may link a stray file to
a stale item. So the folder must appear whole.

1. Copy to `<library>/.dalsegno-tmp/<name>/`, which Plex ignores as a dot-directory, on the
   same filesystem as the target.
2. Verify sizes, apply the configured mode.
3. Rename into `<output_dir>/<name>/`.
4. Remove local work files, once the transfer is recorded.

The job is idempotent. On retry, a target folder that passes verification counts as done,
and a leftover temporary folder is removed and copied again. A target that fails
verification is reported and never overwritten.

## Plex

Apart from the rescan request, access is read-only (D-13):

1. Request `/library/sections/<id>/refresh` with the token.
2. Poll the section for the file path, with a timeout.
3. Set `plex_status`, and show `confirmed` or `failed` with the troubleshooting hint from
   measured-facts.
