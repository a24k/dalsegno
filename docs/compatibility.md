# Compatibility

What an update within 1.x keeps working, decided in
[D-37](decisions.md#d-37-what-1x-keeps-compatible). A change that breaks any of this waits for 2.0.

| Part | Kept throughout 1.x | May change |
| --- | --- | --- |
| Database | Any later 1.x release opens the database of an earlier one, 0.5 and up, and migrates it at start. | The schema, in a minor release only. |
| Configuration | File keys, environment variables, command options that set the service up, and setting keys, with their meaning. | New ones. One may be replaced: the old one then keeps working, with a warning in the log and the start notification, for at least one minor release before it goes. |
| API | The routes, methods, fields and error codes of `/api/v1`, and the events of `GET /events`. | New routes, optional parameters, fields, events and codes, so a client ignores what it does not know. Error messages. Removing or redefining anything needs `/api/v2`. |
| CLI | Command names, arguments and options, and the fields of `--json`, which are the API's. | Output meant for people. |
| Exports | The default naming template and suffix, the files in a folder and the NFO's elements, as they decide what the library holds. | New behaviour that a program or setting turns on. Files already written are never renamed. |
| Image | The mount points `/data`, `/config` and `/library`, port 8737, and the user 1000:1000. | The base system, and the versions of yt-dlp, ffmpeg and Deno. |

Not covered: the Rust crates, the layout of the Web UI, the files under `/data`, the wording of
notifications, and what the analysis concludes, which is meant to get better.

## Going back

Migrations only move forward, and an older release refuses a database that a newer one has
migrated. Going back over a schema change therefore needs a copy of the database from before the
update, so back it up first. A patch release never changes the schema, so going back within one
minor version needs nothing.

## How a break is announced

The release notes of every minor release say whether it changes the schema and which keys or options
it deprecates, with what replaces them. A 2.0 lists each break and what to do about it.

One kind of break may come in any release: when YouTube changes, or a security fix needs it, keeping
the service working and safe comes first. The release notes then say so at the top.
