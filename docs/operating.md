# Operating dalsegno

Installing, configuring, updating and repairing the service. What an update may change is in
[compatibility](compatibility.md).

## Install

The image `ghcr.io/a24k/dalsegno` holds the service, the CLI, yt-dlp, Deno and ffmpeg, so the host
needs only Docker with Compose.

1. Copy [`compose.example.yaml`](../compose.example.yaml) to `compose.yaml`, and set the image's
   version, the library path and the time zone. Secrets go in `.env` beside it.
2. Make the volumes with the owner the service runs as, which is 1000:1000 unless `DALSEGNO_UID` and
   `DALSEGNO_GID` say otherwise. That user must also be able to write to the library.

   ```sh
   mkdir -p data config
   sudo chown 1000:1000 data config
   ```

3. Start it, register a stream and follow it. Everything after the first line can also be done in the
   Web UI.

   ```sh
   docker compose up -d
   docker compose exec dalsegno dalsegno add <video-id>
   docker compose exec dalsegno dalsegno start <video-id>
   docker compose exec dalsegno dalsegno status
   ```

| Volume | Holds | Where |
| --- | --- | --- |
| `/data` | The database, the fragments and the work area. | Local disk: SQLite's locking is not safe on a network share. |
| `/config` | The cookie file, and a settings file if you use one. Read-only is enough. | Anywhere. |
| `/library` | Finished exports. | Local or NAS. |

Audio takes about 18 GB for each stream with the default 14 days, and each version of a loop keeps one
cycle for good. Exports need twice their own size for a while, on top of 10 GiB that they leave free
for the recording. [Disk usage](#disk-usage) tells how it develops.

### Behind a proxy

The API has no login of its own. The example publishes the port on loopback only; anything wider needs
an authenticating reverse proxy in front (D-20). Set `DALSEGNO_PUBLIC_URL` to the address the proxy
serves, because the service answers only to loopback names, IP addresses and that host. A proxy on the
same Docker network reaches `dalsegno:8737`, and the port then needs no publishing. It must pass
`GET /api/v1/events` on without buffering, or the pages stop updating by themselves.

## Configuration

**Bootstrap values** are read at start from environment variables, or from `config.toml`: the file
`DALSEGNO_CONFIG` names, else `~/.config/dalsegno/config.toml`, which is under `/data` in the image. An
environment variable wins over the file. Each file key is the variable's name without `DALSEGNO_`, in
lower case, and a key the service does not know stops it.

| Variable | Default | Meaning |
| --- | --- | --- |
| `DALSEGNO_DATA` | `/data` in the image | Database, fragments and work area. Required. |
| `DALSEGNO_LIBRARY` | none | Library root that finished folders move into. |
| `DALSEGNO_BIND` | `127.0.0.1:8737` | Address of the API. |
| `DALSEGNO_COOKIES` | none | Cookie file for yt-dlp. |
| `DALSEGNO_WEBHOOK` | none | Notification webhook. It can embed a secret, so it is never logged. |
| `DALSEGNO_WEBHOOK_FORMAT` | `slack` | `slack`, `mattermost` (attachments) or `ntfy` (plain text). |
| `DALSEGNO_PUBLIC_URL` | none | Base of the links in notifications. |
| `DALSEGNO_LIBRARY_MODE` | `640` | Octal mode of exported files in the library. |
| `DALSEGNO_LIBRARY_OWNER` | none | `uid:gid` of exported files, when they must differ from the service's. Needs root with the capabilities in `compose.example.yaml`. |
| `DALSEGNO_PLEX_URL`, `DALSEGNO_PLEX_TOKEN`, `DALSEGNO_PLEX_SECTION` | none | Optional: a Plex server and library section to ask for a scan after publishing. All three are needed. |

`DALSEGNO_IP_POLICY` (`v6-first` by default, else `v4-first`, `v6-only` or `v4-only`) is read from the
environment or the `--ip-policy` option, not from the file. IPv6 needs a Docker network with IPv6
enabled; without it IPv4 is used.

**Operational settings** can also be changed while the service runs, on the settings screen or with
`dalsegno set key=value`. The change applies at once and is kept in the database, where it wins over the
environment until `dalsegno set --reset key`.

| Setting | Starts from | Default | Meaning |
| --- | --- | --- | --- |
| `timezone` | `TZ` | `UTC` | Time zone of every time shown, of export names and of the daily summary, such as `Asia/Tokyo`. |
| `daily_summary` | `DALSEGNO_DAILY_SUMMARY` or the file | `off` | When a summary of every stream goes out, as `HH:MM`. |
| `requests_per_second` | `DALSEGNO_REQUESTS_PER_SECOND` | `4` | Requests to YouTube started each second, shared by every stream and job. |
| `concurrency` | `DALSEGNO_CONCURRENCY` | `4` | Requests in flight, from 1 to 64. |

An optional value that cannot be read is left off rather than stopping the recording. The log and the
notification at start name it.

The CLI finds the service at `DALSEGNO_URL`, or `--url`, which is `http://127.0.0.1:8737` by default.

## Update

Pin an exact release such as `1.0.0`, or a line such as `1.0` to get its patch releases (D-32).
`latest` moves to new minor and major versions too. Release candidates (`-rc.N`) move neither.

1. Read the [release notes](https://github.com/a24k/dalsegno/releases). They say when the database
   schema changes.
2. If it does, [back up the database](#back-up).
3. Raise the version in `compose.yaml`, then `docker compose pull` and `docker compose up -d`.

The service migrates the database when it starts and logs `database migrated`. It resumes interrupted
jobs and fetches what it missed while it was down, as long as that is still in the DVR, and it notifies
that it started, with its version. YouTube changes often, so an update that only raises yt-dlp matters
too.

**Going back** within one minor version is a matter of the older version in `compose.yaml`. Over a schema
change, the older version stops with `the database has schema version N, newer than this program`: put
the backup back first, as below.

**From 0.7 or older**, three things change. The database schema does, so back it up. The service no
longer runs as root, so give its user what root
made before the first start; otherwise it stops with an error naming `/data`, or exports cannot be
published. And times follow `TZ` instead of Japan time. A 1.0.0 release candidate before `-rc.2` has the
old schema too.

```sh
docker compose down
sudo chown -R 1000:1000 data
sudo find /path/to/library -user root -exec chown 1000:1000 {} +
```

## Back up

| What | Back it up? |
| --- | --- |
| `data/dalsegno.sqlite3` | Yes. Streams, programs, versions, changes, clips, settings and the loudness envelopes that comparison uses. |
| `compose.yaml`, `.env`, `config/` | Yes, as secrets: they can hold a webhook URL, a Plex token and cookies. |
| The library | As you do for the rest of your media. |
| `data/fragments/` | Optional, and large. Audio of the last few days is fetched again. Older audio and video cannot be, so without it a clip cannot be cut from an older version. |
| `data/work/` | Only for clips that were built and not yet published. |

Copying the database file while the service runs can miss what is still in its `-wal` file. Let SQLite
make the copy instead, with the `sqlite3` command on the host, as the owner of `data` or as root:

```sh
sqlite3 data/dalsegno.sqlite3 ".backup 'dalsegno-backup.sqlite3'"
```

Without `sqlite3`, stop the service and copy `data/dalsegno.sqlite3` along with any
`dalsegno.sqlite3-wal` and `dalsegno.sqlite3-shm`.

**To restore**, stop the service, move the three files away, put the copy in place as
`data/dalsegno.sqlite3` with the owner the service runs as, and start the version that made it or a later
one. The service fetches what it lacks since the backup, and the next sweep brings the fragments and the
database into line.

## Disk usage

A sweep runs once a day. It removes what no version, change or clip holds: audio 14 days after it was
fetched, and video at once. A stream's page shows what each track has on disk, what keeps it and what
the next sweep removes, with a chart of what each sweep left and the free space on the data volume. `dalsegno
status` gives the sizes, and the daily summary has them with what the last sweep removed.

What is held for a version, a change or a clip is not removed by age. If free space keeps falling, look
there first. A sweep that fails sends a notification, as the disk fills until one succeeds.

## Troubleshooting

Start with the stream's page, which gives the reason for an error, and with `docker compose logs dalsegno`.
**Settings > Run diagnostics**, or `dalsegno doctor --stream <video-id>`, checks the tools, the network and
whether the stream's address resolves.

### States of a stream

| State | Meaning | What to do |
| --- | --- | --- |
| `registered` | Added and not followed yet. | Start it. |
| `backfilling` | Following the head, and fetching the recent past. | Wait. |
| `recording` | Following the head. Fragments to fill are fetched in the background. | Nothing. |
| `paused` | Stopped by a person. | Start it. What is still in the DVR is fetched. |
| `error` | Following failed, for the reason shown. It is tried again after 30 seconds, then at growing intervals up to 10 minutes, or after hours when YouTube refused every address. | See below if it does not recover by itself. |
| `ended` | YouTube says that the stream is over. It is final. | Add the new stream, and link it to the same program to go on comparing. |

A **lost** fragment left the DVR before it could be fetched, and the recording keeps that hole.

### Problems

| What you see | Likely cause | What to do |
| --- | --- | --- |
| `URL resolution failed, yt-dlp may need updating` | YouTube changed. | Update to the newest release. |
| `the origin asked for a bot check`, or `the origin refused every address` | YouTube suspects the address. | Wait, as it is tried again in hours. Lower `requests_per_second`, or try the other family with `DALSEGNO_IP_POLICY`. As a last resort give yt-dlp a cookie file with `DALSEGNO_COOKIES`; use a separate account, as it could be blocked. |
| `the data directory /data is not writable` | The volume belongs to another user. | `chown` it to the user the service runs as. |
| `the database has schema version N, newer than this program` | An older version was started on a newer database. | Go back to the newer version, or restore the backup. |
| `the export needs about ... kept free for recording`, or `the export stopped, as the disk fell under ...` | Less than 10 GiB would stay free. | Free some space, then export again. The draft is kept. |
| `Sweep failed` in a notification | The disk refuses writes, or a file under `/data` belongs to another user. | Mend what the message names, then run `docker compose exec dalsegno dalsegno sweep`. |
| `fragment storage failed` | The disk is full or refuses writes. | Free some space. Following goes on by itself. |
| `fragments of this range have left the DVR` | The video was not fetched in time. | It cannot be recovered. A part that still loops can be cut from the latest cycle. |
| The page does not open through the proxy, though it does at the host | `DALSEGNO_PUBLIC_URL` does not match. | Set it to the proxy's address and restart. |
| "Live updates paused, reconnecting" stays | The proxy buffers or closes `/api/v1/events`. | Turn buffering off for it. |
| No notifications | No webhook is set, or it fails. | Look for `notification not sent` in the log. Messages wait in the database and go out once it works. |
| Times are in UTC | `TZ` is not set. | Set it, or the time zone on the settings screen. |
