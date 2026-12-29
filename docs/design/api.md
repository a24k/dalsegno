# API, CLI and Web UI

## Conventions

- Base path `/api/v1`. JSON.
- Envelope:

  ```json
  { "success": true, "data": {}, "error": null, "meta": { "total": 0, "page": 1, "limit": 50 } }
  ```

- Errors carry a stable `code` and a readable `message`, with internals in logs only.
- List endpoints paginate.
- Requests are parsed into validated types at the handler boundary.
- Long operations return `202` with a job ID.
- `GET /clips/{id}/candidates` and `GET /doctor?stream=<id>` start work, so outside a browser they
  need the header `X-Dalsegno-Client`, with any value. The Web UI and the CLI send it.

## Endpoints

| Operation | Endpoint | CLI |
| --- | --- | --- |
| Register stream | `POST /streams` | `dalsegno add <id>` |
| List streams | `GET /streams` | `dalsegno status` |
| Stream detail, edit | `GET`, `PATCH /streams/{id}` | `dalsegno set --stream` |
| Disk usage | `GET /streams/{id}/storage` | `dalsegno status` |
| Disk usage over time | `GET /streams/{id}/storage/samples` | n/a |
| Start, stop | `POST /streams/{id}/start`, `/stop` | `dalsegno start`, `stop` |
| Link to program | `POST /streams/{id}/link` | `dalsegno link <id> <program>` |
| List, create programs | `GET`, `POST /programs` | `dalsegno programs`, `program` |
| Program detail, edit | `GET`, `PUT /programs/{id}` | `dalsegno program`, `set --program` |
| Versions | `GET /programs/{id}/versions` | `dalsegno versions` |
| Changes | `GET /changes`, `GET /programs/{id}/changes` | `dalsegno scan` |
| Change detail | `GET /changes/{id}` | `dalsegno diff` |
| Comparison | `GET /changes/{id}/diff` | `dalsegno diff` |
| Dismiss change | `POST /changes/{id}/dismiss` | `dalsegno dismiss` |
| Create clip | `POST /clips` | `dalsegno clip` |
| Clip detail, edit | `GET`, `PATCH /clips/{id}` | `dalsegno clip` |
| Boundary candidates | `GET /clips/{id}/candidates` | `dalsegno refine` |
| Preview | `GET /clips/{id}/preview` (Range) | n/a |
| Thumbnail sprite | `GET /clips/{id}/sheet` | n/a |
| Export, transfer | `GET`, `POST /clips/{id}/export` | `dalsegno export` |
| Poster frame | `GET /clips/{id}/poster` | n/a |
| Known material | `GET`, `POST /programs/{id}/known-clips`, `DELETE /programs/{id}/known-clips/{clip}` | `dalsegno known` |
| Jobs | `GET`, `POST /jobs`, `GET /jobs/{id}`, `POST /jobs/{id}/cancel` | `dalsegno jobs`, `fetch` |
| Settings | `GET`, `PUT /settings` | `dalsegno set` |
| Diagnostics | `GET /doctor` | `dalsegno doctor` |
| Events | `GET /events` (SSE) | n/a |

`GET /streams/{id}/storage` gives what a stream has on disk: the `total` (`fragments` and `bytes`)
and its `tracks`, the audio and the video first, stored or not. Each has its `itag`, its `kind`
(`audio`, `video`, or `other` for a format fetched by hand), its `format` in words or null for an
itag the service does not know, and its `first` and `last` stored fragment as `sq`, stream `time`
and wall clock `at` (null before the stream is followed). Its own `total` is split by what keeps a
fragment: `held` by a live hold (D-11, D-12), `recent` by nothing but the 14 days of audio, and
`removable` by nothing, so that the next sweep may remove it. The sizes are added up from the
`fragments` rows, so the call reads no files, but it reads every row of the stream, so live
updates leave it out and the Web UI asks once a minute.

`GET /streams/{id}/storage/samples` pages what each sweep since the stream was registered left of
it, newest first. Each has when the sweep ran (`at`), what it `removed` of all streams (`fragments`
and `bytes`), the bytes `free` on the data volume after it (null if they could not be read), and
the `tracks` that had fragments: `held` by a live hold, the part of that which holds of versions
alone keep (`version_only`), and `unheld`, which a later sweep may remove.

SSE events are `job.progress`, `stream.state`, `change.updated` (D-33). Each one's `data` is
the object the jobs, streams or changes list returns for that ID, sent when it is new or
differs, within about a second. A `resync` event tells a page that fell behind to refetch, and
opens each connection, so a page refetches whenever it connects. Its `data` is
`{"version": ..., "timezone": ...}`: the version of the running service, which the Web UI shows on
every screen, and the zone it shows times in (D-36). A new time zone sends every page a `resync`.
The Web UI reconnects with a backoff from 1 s to 30 s.

`POST /jobs` takes `{"kind": ...}` with `backfill` (`stream`, optional `hours` up to 120),
`features`, `analysis` (`stream`), `sweep`, or `fetch` (`stream`, `itag`, `first`, `last`, at
most 100000 fragments into the library), and answers `202` with the queued job. Stream IDs are
the numeric IDs of `/streams`.

`POST /streams` takes `{"stream": <video ID or URL>}`, waits for the probe, which can take
minutes, and answers `201` with the `stream` and the `probe`. A stream already registered is a
`409` `already_registered`, audio that does not pass its checks a `422` `no_audio`, and any
other failed probe a `502` `probe_failed` with the reason in the service log. `PATCH
/streams/{id}` takes `{"title"}` of 1 to 300 characters, none of them control characters.
`POST /streams/{id}/link` takes `{"program": <id>}` and is refused with `409` when the program has versions from another
stream, which analysis cannot continue yet, or when the stream already has versions under its
own program. A program is `short_name`, `output_dir`, `name_template`, `addition_suffix`,
`artist`, `content_date`, `description` and `audio_language` (a three-letter ISO 639-2 code), the
first two required and the template and suffix defaulting; `POST` answers `201` and `PUT` replaces
the whole of it, and each answer adds the `stream_ids` linked to it. The folder, the template, the
language and the texts, of at most 4096 bytes each and without control characters, are checked
before anything is stored.
`GET /programs/{id}/versions` and `/changes` page newest first. A stream stores a known clip
from its envelope with `POST /programs/{id}/known-clips`, which takes `name`, `stream`, `start`
and `end` in stream time, at most 1800 s long, and is refused with `409` where the stored
envelope does not cover the stretch. Known clips are stored now, and analysis masks them from
M7.

`GET /changes/{id}` adds the regions with their IDs, the old and new version IDs and the clips
chosen from the change. A change, there and in the lists, says whether it is `exported`: exported
clips of it hold 90% of every `new` and `revival` region, or of every `deleted` one when it added
none. Any airing counts, in a later cycle and in a later version too, and several clips count
together. Each `new`, `revival` and `deleted` region says the same of itself (`exported`).
Each `new` and `revival` region also says how much of its first airing is stored as
video (`video`: `stored`, `partial` or `missing`), whether that airing is still in the DVR
(`first_airing_in_dvr`, `null` before the stream is followed), and where it lies in the latest
whole cycle of the version on air (`latest`): `{"state": "placed", "start", "end", "version",
"changed_inside"}`, each edge carried through each later change's matched regions (an edge in a
silence goes with the nearest match, and a stretch may wrap the later held cycle), with
`changed_inside` set when a later change put something inside or took something out; or
`{"state": "unplaced", "reason"}` with `reshaped` (a later change removed its start or end),
`other_stream`, `not_followed` or `no_new_version`. Regions also carry `match_version`. `GET /changes/{id}/diff` gives two bars, `old` and `new`, each from the
start of its cycle with its `period`, the regions in each with their IDs and the
`video_boundaries` that fall inside them, and the self-`checks`. The old bar's regions carry the
video boundaries of the change that made the old version, projected into its cycle; they are song
boundaries. A provisional change has no `new` bar. `POST /changes/{id}/dismiss` closes a provisional or confirmed change, answers with
the change as `GET` does and lets its holds lapse 7 days later; a change already closed is a
`409`. A clip is a draft from its first selection until it is exported, under one ID. `POST
/clips` takes `change`, `kind` (`cycle` or `addition`), `start` and `end` in stream time and
optionally `version`, which must be the change's old or new version, and answers `201` with the
clip; a cut must start at 0 or later, end after it starts and last at most 7 days, and an
unknown change is a `404`. `PATCH /clips/{id}` takes any of `kind`, `start` and `end`, and is
refused with `409` once the clip is exported, or while an export of it waits or runs. A
`start` moves back to the keyframe that begins
the stored audio fragment holding it (D-06), and a `start` with no stored audio is a `409`; an
`end` is stored as given. A clip shows `id`, `state` (`draft` or
`exported`), `kind`, `change_id`, `version_id`, `stream_id`, `start`, `end`, `name`,
`duration`, `output_path` and `plex_status`.

`GET /clips/{id}/candidates` gives `clip`, and for each edge, `start` and `end`, a report with
the `window` of stream time its files cover, the `preview_start` of the preview's first frame,
the `keyframes`, the `black` and `silence` intervals, the `starts` and `ends` candidates best
first (an end's `edge` is `sound_stops`, `sound_returns`, `region_ends`, `black_begins` or
`black_ends`), whether detection was `relaxed` and the `sprite` (`start`, `interval`, `count`,
`columns`, `rows`, `tile_width`, `tile_height`; tile i shows `start + i·interval`, left to right
then top to bottom, or null for a report made before it); a cycle clip also has its measured `period`. All
times are stream time, and nothing names a path or URL. A report is shown only while its edge
stays within 15 s of where it was examined and has the sprite its window allows (a report
made before sprites is made again); the job centres its work on the edge, so this holds
even where the stored data ends. When a draft lacks a current report, or a
cycle lacks its period, the call queues the `candidates` job, or finds the one already waiting,
and answers `202` with the same body and the job in `job`; the caller asks again once the job
has finished. Otherwise it answers `200` with `job` null, and an exported clip always does and
queues nothing. `GET /clips/{id}/preview?edge=start|end` serves that edge's H.264 preview as
`video/mp4` with `Range` requests (a single range of `a-b`, `a-` or `-n` gives `206`, one past
the end `416`), and `GET /clips/{id}/sheet?edge=start|end` its thumbnail sprite as `image/jpeg`.
A bad `edge` is a `400`, and an edge without a current file a `404`.

`GET /clips/{id}/export` gives the `clip`, `built_only` (exported but still in the work area),
the `proposal` for a draft, the export `job` waiting or running for the clip, and whether a
`library` and `plex` are set. The proposal holds the `kind` that shapes the name (`first_cycle`,
`cycle` or `addition`), the `name` from the program's template, the `title`, `artist`, `date` and
`description` tags (the date is the program's content date or else the name's date in the service's time zone, and
a cycle without a program description says it is the whole loop, from when and how long), an
addition's `poster_seconds`, the cut's `start` and `duration`, the
`named_at` moment in Unix seconds, a cycle's `air` check (`from`, `until`, `passes`), a cycle's
`period` (the period a cycle should last, in seconds: the measured one when it is current for the
clip's start, else the version's; `null` for an addition), whether the name is already taken, and
`space`: the bytes the export `needed` (not counting the reserve), what is `free` on the tighter of
the fragment and work directories, the `reserve` kept free for recording (10 GiB) and whether it is
`enough`. `POST /clips/{id}/export` takes any of `name`, `artist`, `date`,
`description`, `poster_seconds`, `override_air_time`, `accept_length` and `publish` (default `true`), checks that
the export can succeed, queues one `export` job and answers `202` as `GET` does, with the job.
A bad name, tag or poster time is a `400`. A poster time outside the cut, a taken name
(`name_taken`), a job already waiting
(`export_running`), publishing with no library, a cycle outside its air time without the
override, a cycle more than 1 s off its `period` without `accept_length`, a disk without the
space (`no_space`) and a clip already in the library are each a `409`. The job holds the cut's fragments,
fetches what is missing, builds the folder in the work area and turns the draft into an exported
clip, keeping both boundaries with the candidates offered for them (FR-E14). With `publish` it
then moves the folder into the library and asks Plex, and a second `POST` with `publish` moves a
clip that was only built. `GET /clips/{id}/poster?at=<s>` serves the frame `s` seconds into a
draft as `image/jpeg`, from stored video only: no stored video there is a `404`, a time outside
the cut a `409`.

`GET /settings` gives each operational setting with its `value`, the `default` from the file,
environment or flags, and whether it is `overridden`, and the bootstrap values with secrets and
the cookie file only as set or not. `PUT /settings` takes the keys to change, or null to drop an
override, and applies them at once (D-24): `concurrency`, `requests_per_second`, `daily_summary`
(`HH:MM` or `off`) and `timezone` (an IANA name). A bootstrap key is refused as `bootstrap_setting`.

`GET /doctor` runs the diagnostics in the service, and with `?stream=<id>` also resolves the
stream's URL over each family and probes its formats. A failed probe says so, with the reason in
the service log. One stream is checked at a time, and a second request meanwhile is a `409`
`check_running`.

## CLI

`dalsegno serve` runs the service. `DALSEGNO_URL` selects it, with `http://127.0.0.1:8737` as
default. Output is human-readable by default, or `--json` for scripts.

These go through the service, and need it running:

```text
dalsegno status
dalsegno jobs
dalsegno changes
dalsegno start <id>
dalsegno stop  <id>
dalsegno add      <id>
dalsegno program  <id> --short-name <name> --output-dir <dir> [--template <t>] [--suffix <s>]
                  [--artist <a>] [--date <d>] [--description <d>] [--audio-language <code>]
dalsegno programs
dalsegno link     <id> <program>
dalsegno versions <program>
dalsegno known    <program> [--add <name> --stream <id> --from <s> --to <s>] [--remove <clip>]
dalsegno diff     <change>
dalsegno dismiss  <change>
dalsegno clip     --change <change> --kind <cycle|addition> --from <s> --to <s> [--version <v>]
dalsegno clip     --change <change> --region <region> --latest
dalsegno clip     <clip> [--kind <k>] [--from <s>] [--to <s>]
dalsegno refine   <clip>
dalsegno export   <clip> [--name <n>] [--artist <a>] [--date <d>] [--description <d>]
                  [--poster <s>] [--override-air-time] [--accept-length] [--no-publish]
dalsegno doctor   [--stream <id>]
dalsegno set      [<key>=<value>]... [--reset <key>]...
dalsegno set      --stream <id> title=<title>
dalsegno set      --program <program> <key>=<value>...
dalsegno fetch    <id> --itag <n> --first <sq> --last <sq>
dalsegno backfill <id> [--hours <n>]
dalsegno features <id>
dalsegno sweep
```

`fetch`, `backfill`, `features` and `sweep` queue a job and print it, and `dalsegno jobs` follows
it. `doctor --stream` and `add` probe the stream, which can take a few minutes. `set` shows the
shared operational settings, and changes them when given `key=value` or `--reset key`. With
`--stream` it changes a stream's title, and with `--program` the given fields of a program,
which cannot go with `--reset`. `program` changes the program a stream has, or makes one and
links it, and `known` lists a program's known clips. `diff` shows a change's two bars, each from
the start of its cycle, with the video boundaries and the checks, and `dismiss` closes the
change. `clip` starts a draft from a change, or shows a clip, or reshapes a draft when given
`--kind`, `--from` or `--to`. `refine` asks for a draft clip's boundary candidates, waits for the
`candidates` job when the service has to make them (it follows the job every 2 s, for at most
30 minutes), and shows each edge's candidates best first and, for a cycle, the measured period.
`export` queues a clip's export with what it was given in place of the proposals, waits for the
job (for at most 12 hours) and shows the name, the folder and Plex's answer. With `--no-publish`
it stops once the folder is built in the work area, and running `export` again moves it into the
library.

A running job that reports progress shows its share done and, from its pace so far, about how
long is left. Backfill reports after each 500 fragments, and export after each step, and the API
returns it as `progress` from 0 to 1. An export's progress counts only the fragments still to
fetch and the build, weighted by their expected time.

A stream shows its holes as fragments, of every format: `open_fragments` are in gaps still to be
filled, and `lost_fragments` in gaps that left the DVR first, which stay holes. `status` shows them
as `12 to fill, 0 lost`. A new or restarted stream has fragments to fill until backfill catches
up, and a lost fragment is one the recording will never have. `status` also gives each stream's size
on disk, what holds keep of it and what the next sweep removes, and with `--json` the whole of
`storage`.

Offline commands read files and never need the service (FR-N11). Passing `--env` selects
offline mode; otherwise `scan` and `diff` call the API (`diff` then takes a change instead):

```text
dalsegno envelope --fragments <dir> --first <sq> --last <sq> --output <file>
dalsegno period   --env <file> [--min <s>] [--max <s>]
dalsegno scan     --env <file> --period <s> [--from <s>]
dalsegno diff     --env <file> --period <s> --against <file> --against-period <s> [--known <file>]
```

Envelope input accepts `.npy` so that existing Python results can be used directly.

`program` is optional. A stream gets a program from its title the first time analysis or a cut
needs one, so changes are noticed without it, and `program` then changes the names in place.

Use the CLI when a judgement looks suspicious, for example a region classified as new that
may actually be existing, to inspect the internals, or to export a range chosen by hand with
`clip` and `export`.
Each Web UI operation calls the same API, so it can be reproduced from the CLI.

## Notifications

Every notification links to the relevant Web UI screen. It opens in bold with what happened
and to which stream, then gives the details, then the link as words such as "Open change 7". A post about a change
or a clip names it, as "Change 7 confirmed" or "Clip 5 exported", so it reads without the link.
Deadlines are shown in the service's time zone (D-36) with the hours left. The `slack` format marks this up in
mrkdwn and `ntfy` gets plain text. `mattermost` sends a short message saying it is from
dalsegno and which stream it is about, and an attachment with what happened as its title
(linked to the screen), the details, and the version; its colour is red for a lost gap, a failed
sweep or a stream error, amber for a change, a deadline, an end or a summary with losses or failures, and
green otherwise, as for a dismissed change. A change first seen as audio that matches nothing
has no length yet, and says so instead of a number. An export posts when it ends: where the
clip went, or that it waits in the work area, or why it failed (red), linked to the clip's
export screen. A sweep that fails posts at once with why, linked to the jobs. When `daily_summary` is set, a summary goes
out once a day at that time in the same zone, or at start when the service starts later that day, with a line per stream that has not ended (state,
period, fragments to fill and lost, and what the last sweep left on disk), what that sweep removed
and the space it left free on the data volume, and the jobs that failed since the last one. An
illustrative example, which is not a test oracle:

```text
dalsegno `Example TV`
| Change 7 seen                                (amber, linked to /changes/7)
| +455.0 s so far. Export the old version by 11/04 22:00 JST (48 hours left) before it
| leaves the DVR.
| dalsegno 0.5.0
```

## Web UI

Svelte SPA served from the binary. The screens walk the operator through the steps that were
previously typed as commands in a fixed order. Screens, routes and the requirements they
satisfy:

| Screen | Route | Req |
| --- | --- | --- |
| Dashboard | `/` | FR-U1 |
| Streams | `/streams`, `/streams/:id` | FR-U2 |
| Change detail | `/changes/:id` | FR-U3 |
| Boundary editor | `/clips/:id/edit` | FR-U4 |
| Export | `/clips/:id/export` | FR-U5 |
| Jobs | `/jobs` | FR-U6 |
| Settings and diagnostics | `/settings` | FR-U6 |

Notification links use these routes, built from a configured public base URL.

- **Version strip.** Two aligned bars on the time axis, colour-coded by region class, with
  text labels so that colour is not the only signal. Selecting regions creates clips. Each bar
  starts at a cycle start chosen by timing, so the page turns the old bar until the longest
  region on both starts at the same place; a region that runs past its cycle's end goes on at
  the bar's start as a dashed continuation, and a short changed region keeps a visible width.
- **Boundary editor.** Video preview, seek bar with black, silence and keyframe marks, and the
  frame under the pointer from the edge's thumbnail sprite. A candidate's `Use` also moves the
  playhead there.
  Start snaps to keyframes; numeric entry is available; full keyboard operation.
- **Disk use over time.** On a stream's page, what each sweep left, stacked by what keeps it, and
  the free space below on its own scale. The pointer or the arrow keys choose a sweep, whose
  figures stand above the chart, and a table lists them all.
- **DVR clock.** Shows remaining time wherever export is possible (D-23).
- **Preview.** H.264 clips of the boundary neighbourhood, so Safari can play them.
- **Look.** One plain stylesheet, `web/src/app.css`, holds the design tokens (colour, spacing,
  type, radius, with a dark scheme) and styles tables, forms, buttons, notices and state badges
  the same on every screen. Each section of a screen is a card, and a form of several fields
  lays them side by side. Buttons come in three levels: primary, filled, for the action that moves
  the work on (a form's own button, or `.primary`); plain for a helper; red `.danger` for one
  that stops or removes; a link that acts as a button wears the look as `a.button`. State badges
  are coloured by what they ask: green done, blue under way, amber your turn, red failed, grey
  at rest. Element defaults sit in `:where()` so a screen's own class wins.
  States, notices and destructive buttons carry their meaning in words, not colour alone.

UI text and notifications are English (D-28).
