<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/logo-dark.svg" />
    <img src="docs/logo/logo.svg" alt="dalsegno" height="88" />
  </picture>
</h1>

A self-hosted service that watches YouTube 24-hour streams which replay a fixed playlist (loop
streams), notices when the loop changes, and exports the new full cycle or only the added
section, losslessly, into a library folder.

The name comes from the musical D.S. (dal segno), "repeat from the sign".

> It is built for one operator's personal archive, not for public or shared instances.

## How it works

1. **Record.** Registering a video ID is all it takes. The service follows the live head one
   audio fragment at a time and fills what it missed from the DVR, so analysis always runs on
   local data. Video is fetched only for regions chosen for export or flagged as candidates.
2. **Detect.** It measures the loop period from the audio envelope and compares each cycle with
   the last. When the loop changes, it prefetches the video and sends a notification with the
   DVR deadline.
3. **Decide.** The tool proposes candidates and evidence; a person decides what is new and where
   to cut.
4. **Export.** Cuts start on keyframes and are never re-encoded. Finished folders go into the
   library, laid out so that a media server such as Plex can read them. Asking Plex to scan is
   optional.

Streams that do not loop are reported as such, not forced through the pipeline. Requests to the
origin share one rate limit, to keep its load minimal.

## Running it

The image `ghcr.io/a24k/dalsegno` holds the service, the CLI, yt-dlp and ffmpeg.

```sh
cp compose.example.yaml compose.yaml   # then set the version, the library path and the time zone
mkdir -p data config                   # owned by the user the service runs as, 1000:1000 if unset
docker compose up -d
docker compose exec dalsegno dalsegno add <video-id>
docker compose exec dalsegno dalsegno start <video-id>
```

The Web UI is then at `http://127.0.0.1:8737`. The service has no login of its own, so anything
wider than loopback needs an authenticating proxy in front.

[Operating dalsegno](docs/operating.md) covers installing, every setting, updating, backing up and
what to do when something is wrong. **Coming from 0.7 or older**, read
[its update section](docs/operating.md#update) first, as the service no longer runs as root.

Notifications cover a change, an export, an error and the recovery from it, a hole that can no longer
be filled, a DVR deadline 24 hours ahead, a failed sweep, and each start of the service. Without a
webhook they wait in the database.

## Command line

`dalsegno --help` lists every command. The main ones:

| Command | What it does |
| --- | --- |
| `serve` | Run the service. |
| `add`, `start`, `stop` | Register a stream, and start or stop following it. |
| `status`, `jobs`, `changes` | Show what the running service is doing, with what each stream has on disk. |
| `doctor` | Check tools, the IPv6 route and URL resolution for a stream. |
| `clip`, `refine`, `export` | Shape a clip, see where its edges could go, then build its folder and move it into the library. |
| `envelope`, `period`, `scan`, `diff` | Analyse files offline. |

Commands that read the service go through its API (`--url`, `DALSEGNO_URL`); `--json` prints
machine-readable output.

## Documentation

- [Operating](docs/operating.md): installing, settings, updates, backups and troubleshooting.
- [Compatibility](docs/compatibility.md): what an update within 1.x keeps working.
- [Requirements](docs/requirements.md): goals, non-goals and what each milestone delivers.
- [Roadmap](docs/roadmap.md): milestones and their exit criteria.
- [Decisions](docs/decisions.md): where the design departs from the brief, and why.
- [Design](docs/design/): architecture, acquisition, analysis, data model, export and API.
- [Logo](docs/logo/README.md): how the mark is drawn, and which file goes where.
- [Reference](docs/reference/): measured facts and the verification of each milestone.

## Development

Rust edition 2024, in a workspace whose crates depend downward only:
`core` ← `io`, `store` ← `app` ← `server`, `cli`. The checks are the same as CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo llvm-cov --workspace --ignore-filename-regex 'crates/cli/' --summary-only
```

Tests never reach YouTube. Tests that need real fixtures read them from `DALSEGNO_FIXTURES` and
are skipped without it. Contributors and agents start from [AGENTS.md](AGENTS.md).

## License

[MIT](LICENSE)
