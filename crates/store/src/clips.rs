//! Cuts, with everything needed to make them again (FR-E12).

use crate::database::{Database, StoreError};
use rusqlite::{Connection, OptionalExtension, Row, params};

const CLIP_COLUMNS: &str = "id, name, kind, stream_id, video_itag, audio_itag, sq_first, sq_last,
                            duration, metadata, poster_time, output_path, plex_status";

/// What a clip holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    /// A whole cycle.
    Cycle,
    /// Only an addition.
    Addition,
}

impl ClipKind {
    /// The name stored and shown.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cycle => "cycle",
            Self::Addition => "addition",
        }
    }

    /// Reads the stored name.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "cycle" => Some(Self::Cycle),
            "addition" => Some(Self::Addition),
            _ => None,
        }
    }
}

/// Where a clip stands with Plex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlexStatus {
    /// No rescan was asked for.
    None,
    /// A rescan was asked for.
    Requested,
    /// Plex lists the file.
    Confirmed,
    /// Plex did not list the file in time.
    Failed,
}

impl PlexStatus {
    /// The name stored and shown.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Requested => "requested",
            Self::Confirmed => "confirmed",
            Self::Failed => "failed",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "none" => Some(Self::None),
            "requested" => Some(Self::Requested),
            "confirmed" => Some(Self::Confirmed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// A cut to record.
#[derive(Debug, Clone, PartialEq)]
pub struct NewClip {
    /// Output name, which is unique.
    pub name: String,
    /// What it holds.
    pub kind: ClipKind,
    /// Stream.
    pub stream_id: i64,
    /// Video format.
    pub video_itag: u32,
    /// Audio format.
    pub audio_itag: u32,
    /// First `sq`, whose start is the cut's keyframe.
    pub sq_first: u64,
    /// Last `sq`.
    pub sq_last: u64,
    /// Length, in seconds.
    pub duration: f64,
    /// Tags as written to the mp4, as JSON.
    pub metadata: String,
    /// Stream time of the poster frame, for an addition.
    pub poster_time: Option<f64>,
}

/// A stored cut.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRow {
    /// Row ID.
    pub id: i64,
    /// The recorded values.
    pub clip: NewClip,
    /// Finished folder, once it exists.
    pub output_path: Option<String>,
    /// Where it stands with Plex.
    pub plex_status: PlexStatus,
}

/// A boundary a person confirmed, with what was offered for it (FR-E14).
#[derive(Debug, Clone, PartialEq)]
pub struct NewBoundary {
    /// `start` or `end`.
    pub edge: &'static str,
    /// The time chosen, in stream time.
    pub time: f64,
    /// The candidates report shown for it, as JSON, when there was one.
    pub offered: Option<String>,
}

/// A stored confirmed boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryRow {
    /// The clip it belongs to.
    pub clip_id: i64,
    /// What was recorded.
    pub boundary: NewBoundary,
    /// When it was confirmed, in Unix milliseconds.
    pub confirmed_at: i64,
}

/// How an export finished: what the clip became and the boundaries confirmed for it.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedExport<'a> {
    /// The recorded cut.
    pub clip: &'a NewClip,
    /// The finished folder.
    pub output_path: &'a str,
    /// The boundaries confirmed.
    pub boundaries: &'a [NewBoundary],
    /// When, in Unix milliseconds.
    pub at: i64,
}

/// A clip still being shaped, before export.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewDraft {
    /// What it will hold.
    pub kind: ClipKind,
    /// The change it was chosen from.
    pub change_id: i64,
    /// The version it cuts, when it cuts one.
    pub version_id: Option<i64>,
    /// Stream.
    pub stream_id: i64,
    /// Start of the cut, in stream time.
    pub start: f64,
    /// End of the cut, in stream time.
    pub end: f64,
}

/// Whether a clip has been exported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipState {
    /// Still being shaped.
    Draft,
    /// Cut and written out.
    Exported,
}

impl ClipState {
    /// The name stored and shown.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Exported => "exported",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "draft" => Some(Self::Draft),
            "exported" => Some(Self::Exported),
            _ => None,
        }
    }
}

/// Any clip, as the operator sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipStatus {
    /// Row ID.
    pub id: i64,
    /// Draft or exported.
    pub state: ClipState,
    /// What it holds.
    pub kind: ClipKind,
    /// The change it was chosen from.
    pub change_id: Option<i64>,
    /// The version it cuts.
    pub version_id: Option<i64>,
    /// Stream.
    pub stream_id: i64,
    /// Start of the chosen cut, in stream time.
    pub start: Option<f64>,
    /// End of the chosen cut, in stream time.
    pub end: Option<f64>,
    /// Output name, once exported.
    pub name: Option<String>,
    /// Length of the finished cut, in seconds.
    pub duration: Option<f64>,
    /// Finished folder, once it exists.
    pub output_path: Option<String>,
    /// Where it stands with Plex.
    pub plex_status: PlexStatus,
}

const STATUS_COLUMNS: &str = "id, state, kind, change_id, version_id, stream_id, start_time, \
                              end_time, name, duration, output_path, plex_status";

fn status_from_row(row: &Row<'_>) -> rusqlite::Result<ClipStatus> {
    let state: String = row.get(1)?;
    let kind: String = row.get(2)?;
    let plex: String = row.get(11)?;
    Ok(ClipStatus {
        id: row.get(0)?,
        state: ClipState::parse(&state).ok_or_else(|| invalid(1, &state))?,
        kind: ClipKind::parse(&kind).ok_or_else(|| invalid(2, &kind))?,
        change_id: row.get(3)?,
        version_id: row.get(4)?,
        stream_id: row.get(5)?,
        start: row.get(6)?,
        end: row.get(7)?,
        name: row.get(8)?,
        duration: row.get(9)?,
        output_path: row.get(10)?,
        plex_status: PlexStatus::parse(&plex).ok_or_else(|| invalid(11, &plex))?,
    })
}

fn invalid(column: usize, text: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(column, text.to_string(), rusqlite::types::Type::Text)
}

fn clip_from_row(row: &Row<'_>) -> rusqlite::Result<ClipRow> {
    let kind: String = row.get(2)?;
    let status: String = row.get(12)?;
    Ok(ClipRow {
        id: row.get(0)?,
        clip: NewClip {
            name: row.get(1)?,
            kind: ClipKind::parse(&kind).ok_or_else(|| invalid(2, &kind))?,
            stream_id: row.get(3)?,
            video_itag: row.get(4)?,
            audio_itag: row.get(5)?,
            sq_first: row.get::<_, i64>(6)? as u64,
            sq_last: row.get::<_, i64>(7)? as u64,
            duration: row.get(8)?,
            metadata: row.get(9)?,
            poster_time: row.get(10)?,
        },
        output_path: row.get(11)?,
        plex_status: PlexStatus::parse(&status).ok_or_else(|| invalid(12, &status))?,
    })
}

fn insert_clip_row(connection: &Connection, clip: &NewClip) -> Result<i64, StoreError> {
    connection.execute(
        "INSERT INTO clips (name, kind, stream_id, video_itag, audio_itag, sq_first, sq_last,
                            duration, metadata, poster_time)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            clip.name,
            clip.kind.as_str(),
            clip.stream_id,
            clip.video_itag,
            clip.audio_itag,
            clip.sq_first as i64,
            clip.sq_last as i64,
            clip.duration,
            clip.metadata,
            clip.poster_time,
        ],
    )?;
    Ok(connection.last_insert_rowid())
}

impl Database {
    /// Records a cut, and returns its row ID.
    pub fn insert_clip(&self, clip: &NewClip) -> Result<i64, StoreError> {
        insert_clip_row(&self.connection, clip)
    }

    /// Records a cut with holds on both of its tracks, all or nothing, so that no clip exists
    /// whose fragments a sweep could take.
    pub fn insert_held_clip(&mut self, clip: &NewClip) -> Result<i64, StoreError> {
        self.transaction(|transaction| {
            let id = insert_clip_row(transaction, clip)?;
            for itag in [clip.video_itag, clip.audio_itag] {
                transaction.execute(
                    "INSERT INTO retention_holds (stream_id, itag, sq_first, sq_last, clip_id)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        clip.stream_id,
                        itag,
                        clip.sq_first as i64,
                        clip.sq_last as i64,
                        id
                    ],
                )?;
            }
            Ok(id)
        })
    }

    /// Returns a clip by its row ID.
    pub fn clip(&self, id: i64) -> Result<Option<ClipRow>, StoreError> {
        let row = self
            .connection
            .query_row(
                &format!("SELECT {CLIP_COLUMNS} FROM clips WHERE id = ?1 AND state = 'exported'"),
                params![id],
                clip_from_row,
            )
            .optional()?;
        Ok(row)
    }

    /// Returns a clip by its name.
    pub fn clip_by_name(&self, name: &str) -> Result<Option<ClipRow>, StoreError> {
        let row = self
            .connection
            .query_row(
                &format!("SELECT {CLIP_COLUMNS} FROM clips WHERE name = ?1 AND state = 'exported'"),
                params![name],
                clip_from_row,
            )
            .optional()?;
        Ok(row)
    }

    /// Records a clip that is still being shaped, and returns its row ID.
    pub fn insert_draft(&self, draft: &NewDraft) -> Result<i64, StoreError> {
        self.connection.execute(
            "INSERT INTO clips (state, kind, change_id, version_id, stream_id, start_time, end_time)
             VALUES ('draft', ?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                draft.kind.as_str(),
                draft.change_id,
                draft.version_id,
                draft.stream_id,
                draft.start,
                draft.end,
            ],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Returns any clip, draft or exported.
    pub fn clip_status(&self, id: i64) -> Result<Option<ClipStatus>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {STATUS_COLUMNS} FROM clips WHERE id = ?1"),
                params![id],
                status_from_row,
            )
            .optional()?)
    }

    /// Returns the clips chosen from a change, oldest first.
    pub fn change_clips(&self, change_id: i64) -> Result<Vec<ClipStatus>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {STATUS_COLUMNS} FROM clips WHERE change_id = ?1 ORDER BY id"
        ))?;
        let rows = statement.query_map(params![change_id], status_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Changes a draft's kind and cut. Returns false when the clip is not a draft.
    pub fn update_draft(
        &self,
        id: i64,
        kind: ClipKind,
        start: f64,
        end: f64,
    ) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE clips SET kind = ?2, start_time = ?3, end_time = ?4
             WHERE id = ?1 AND state = 'draft'",
            params![id, kind.as_str(), start, end],
        )?;
        Ok(changed > 0)
    }

    /// Sets the last `sq` once the cut's fragments are known.
    pub fn set_clip_last_sq(&self, id: i64, sq_last: u64) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE clips SET sq_last = ?2 WHERE id = ?1",
            params![id, sq_last as i64],
        )?;
        Ok(())
    }

    /// Records where the finished folder is.
    pub fn set_clip_output(&self, id: i64, path: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE clips SET output_path = ?2 WHERE id = ?1",
            params![id, path],
        )?;
        Ok(())
    }

    /// Records where a clip stands with Plex.
    pub fn set_clip_plex_status(&self, id: i64, status: PlexStatus) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE clips SET plex_status = ?2 WHERE id = ?1",
            params![id, status.as_str()],
        )?;
        Ok(())
    }

    /// Lets the holds of a clip lapse at `at`, once the clip no longer needs its fragments.
    pub fn expire_clip_holds(&self, id: i64, at: i64) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE retention_holds SET expires_at = ?2 WHERE clip_id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    /// Holds a draft's fragments on both tracks while it is exported, replacing any holds an
    /// earlier attempt left.
    pub fn hold_draft(
        &mut self,
        id: i64,
        stream_id: i64,
        itags: [u32; 2],
        sq_first: u64,
        sq_last: u64,
    ) -> Result<(), StoreError> {
        self.transaction(|transaction| {
            transaction.execute(
                "DELETE FROM retention_holds WHERE clip_id = ?1",
                params![id],
            )?;
            for itag in itags {
                transaction.execute(
                    "INSERT INTO retention_holds (stream_id, itag, sq_first, sq_last, clip_id)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![stream_id, itag, sq_first as i64, sq_last as i64, id],
                )?;
            }
            Ok(())
        })
    }

    /// Turns a draft into an exported clip with its finished folder and confirmed boundaries,
    /// all or nothing. Returns false when the clip is not a draft.
    pub fn finish_export(
        &mut self,
        id: i64,
        done: &FinishedExport<'_>,
    ) -> Result<bool, StoreError> {
        self.transaction(|transaction| {
            let clip = done.clip;
            let changed = transaction.execute(
                "UPDATE clips SET state = 'exported', name = ?2, kind = ?3, video_itag = ?4,
                        audio_itag = ?5, sq_first = ?6, sq_last = ?7, duration = ?8,
                        metadata = ?9, poster_time = ?10, output_path = ?11
                 WHERE id = ?1 AND state = 'draft'",
                params![
                    id,
                    clip.name,
                    clip.kind.as_str(),
                    clip.video_itag,
                    clip.audio_itag,
                    clip.sq_first as i64,
                    clip.sq_last as i64,
                    clip.duration,
                    clip.metadata,
                    clip.poster_time,
                    done.output_path,
                ],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            transaction.execute(
                "UPDATE retention_holds SET sq_first = ?2, sq_last = ?3 WHERE clip_id = ?1",
                params![id, clip.sq_first as i64, clip.sq_last as i64],
            )?;
            for boundary in done.boundaries {
                transaction.execute(
                    "INSERT INTO confirmed_boundaries (clip_id, edge, time, offered, confirmed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, boundary.edge, boundary.time, boundary.offered, done.at],
                )?;
            }
            Ok(true)
        })
    }

    /// Returns the boundaries confirmed for a clip, start first.
    pub fn clip_boundaries(&self, clip_id: i64) -> Result<Vec<BoundaryRow>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT clip_id, edge, time, offered, confirmed_at FROM confirmed_boundaries
             WHERE clip_id = ?1 ORDER BY edge DESC",
        )?;
        let rows = statement.query_map(params![clip_id], |row| {
            let edge: String = row.get(1)?;
            Ok(BoundaryRow {
                clip_id: row.get(0)?,
                boundary: NewBoundary {
                    edge: match edge.as_str() {
                        "start" => "start",
                        "end" => "end",
                        _ => return Err(invalid(1, &edge)),
                    },
                    time: row.get(2)?,
                    offered: row.get(3)?,
                },
                confirmed_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::{HoldOwner, NewHold};
    use crate::streams::NewStream;

    fn database() -> Database {
        let database = Database::open_in_memory().unwrap();
        database
            .insert_stream(&NewStream {
                video_id: "AAAAAAAAAAA".to_string(),
                title: "Example".to_string(),
                channel_id: None,
                channel_name: None,
                thumbnail_url: None,
                video_itag: Some(248),
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            })
            .unwrap();
        database
    }

    fn clip(name: &str) -> NewClip {
        NewClip {
            name: name.to_string(),
            kind: ClipKind::Addition,
            stream_id: 1,
            video_itag: 248,
            audio_itag: 140,
            sq_first: 10,
            sq_last: 20,
            duration: 50.0,
            metadata: "{}".to_string(),
            poster_time: Some(90.0),
        }
    }

    #[test]
    fn a_clip_reads_back_as_stored() {
        let database = database();

        let id = database.insert_clip(&clip("Example")).unwrap();

        let found = database.clip(id).unwrap().unwrap();
        assert_eq!(found.clip, clip("Example"));
        assert_eq!(found.plex_status, PlexStatus::None);
        assert_eq!(found.output_path, None);
    }

    #[test]
    fn a_clip_and_its_holds_arrive_together() {
        let mut database = database();

        let id = database.insert_held_clip(&clip("Example")).unwrap();

        let holds: i64 = database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM retention_holds WHERE clip_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(holds, 2);
    }

    #[test]
    fn a_failed_clip_leaves_no_holds() {
        let mut database = database();
        database.insert_held_clip(&clip("Example")).unwrap();

        assert!(database.insert_held_clip(&clip("Example")).is_err());

        let holds: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM retention_holds", [], |row| row.get(0))
            .unwrap();
        assert_eq!(holds, 2);
    }

    #[test]
    fn names_are_unique() {
        let database = database();
        database.insert_clip(&clip("Example")).unwrap();

        assert!(database.insert_clip(&clip("Example")).is_err());
    }

    #[test]
    fn a_clip_is_found_by_name() {
        let database = database();
        let id = database.insert_clip(&clip("Example")).unwrap();

        assert_eq!(database.clip_by_name("Example").unwrap().unwrap().id, id);
        assert_eq!(database.clip_by_name("Other").unwrap(), None);
    }

    #[test]
    fn progress_is_recorded() {
        let database = database();
        let id = database.insert_clip(&clip("Example")).unwrap();

        database.set_clip_last_sq(id, 19).unwrap();
        database.set_clip_output(id, "/library/Example").unwrap();
        database
            .set_clip_plex_status(id, PlexStatus::Confirmed)
            .unwrap();

        let found = database.clip(id).unwrap().unwrap();
        assert_eq!(found.clip.sq_last, 19);
        assert_eq!(found.output_path.as_deref(), Some("/library/Example"));
        assert_eq!(found.plex_status, PlexStatus::Confirmed);
    }

    #[test]
    fn holds_of_a_clip_can_lapse() {
        let database = database();
        let id = database.insert_clip(&clip("Example")).unwrap();
        let hold = database
            .insert_hold(&NewHold {
                stream_id: 1,
                itag: 248,
                sq_first: 10,
                sq_last: 20,
                owner: HoldOwner::Clip(id),
            })
            .unwrap();

        database.expire_clip_holds(id, 1_000).unwrap();

        let expires: Option<i64> = database
            .connection()
            .query_row(
                "SELECT expires_at FROM retention_holds WHERE id = ?1",
                [hold],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(expires, Some(1_000));
    }

    #[test]
    fn all_kinds_and_statuses_read_back() {
        for kind in [ClipKind::Cycle, ClipKind::Addition] {
            assert_eq!(ClipKind::parse(kind.as_str()), Some(kind));
        }
        for status in [
            PlexStatus::None,
            PlexStatus::Requested,
            PlexStatus::Confirmed,
            PlexStatus::Failed,
        ] {
            assert_eq!(PlexStatus::parse(status.as_str()), Some(status));
        }
    }

    fn draft() -> NewDraft {
        NewDraft {
            kind: ClipKind::Addition,
            change_id: 1,
            version_id: None,
            stream_id: 1,
            start: 100.0,
            end: 400.0,
        }
    }

    fn database_with_change() -> Database {
        let database = database();
        database
            .connection()
            .execute_batch(
                "INSERT INTO programs (id, short_name, name_template, addition_suffix, output_dir)
                   VALUES (1, 'Example TV', '{name}', 'x', 'Example TV');
                 INSERT INTO changes (id, program_id, stream_id, detected_at, state)
                   VALUES (1, 1, 1, 0, 'provisional');",
            )
            .unwrap();
        database
    }

    #[test]
    fn a_draft_reads_back_with_its_cut() {
        let database = database_with_change();

        let id = database.insert_draft(&draft()).unwrap();

        let found = database.clip_status(id).unwrap().unwrap();
        assert_eq!(
            (found.state, found.kind, found.start, found.end, found.name),
            (
                ClipState::Draft,
                ClipKind::Addition,
                Some(100.0),
                Some(400.0),
                None
            )
        );
    }

    #[test]
    fn a_draft_is_not_an_exported_clip() {
        let database = database_with_change();
        let id = database.insert_draft(&draft()).unwrap();

        assert_eq!(database.clip(id).unwrap(), None);
    }

    #[test]
    fn an_exported_clip_has_a_status_without_a_cut() {
        let database = database();
        let id = database.insert_clip(&clip("Example")).unwrap();

        let found = database.clip_status(id).unwrap().unwrap();

        assert_eq!(
            (
                found.state,
                found.name.as_deref(),
                found.start,
                found.duration
            ),
            (ClipState::Exported, Some("Example"), None, Some(50.0))
        );
    }

    #[test]
    fn a_change_lists_its_clips_in_order() {
        let database = database_with_change();
        let first = database.insert_draft(&draft()).unwrap();
        let second = database.insert_draft(&draft()).unwrap();

        let ids: Vec<i64> = database
            .change_clips(1)
            .unwrap()
            .iter()
            .map(|clip| clip.id)
            .collect();

        assert_eq!(ids, [first, second]);
        assert!(database.change_clips(2).unwrap().is_empty());
    }

    #[test]
    fn a_draft_can_be_reshaped_but_an_exported_clip_cannot() {
        let database = database_with_change();
        let id = database.insert_draft(&draft()).unwrap();
        let exported = database.insert_clip(&clip("Example")).unwrap();

        let changed = database
            .update_draft(id, ClipKind::Cycle, 10.0, 20.0)
            .unwrap();
        let refused = database
            .update_draft(exported, ClipKind::Cycle, 10.0, 20.0)
            .unwrap();

        let found = database.clip_status(id).unwrap().unwrap();
        assert_eq!(
            (changed, refused, found.kind, found.start, found.end),
            (true, false, ClipKind::Cycle, Some(10.0), Some(20.0))
        );
    }

    fn hold_count(database: &Database, id: i64) -> i64 {
        database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM retention_holds WHERE clip_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn finished<'a>(clip: &'a NewClip, boundaries: &'a [NewBoundary]) -> FinishedExport<'a> {
        FinishedExport {
            clip,
            output_path: "/work/clip-1/Example",
            boundaries,
            at: 7,
        }
    }

    #[test]
    fn holding_a_draft_again_replaces_its_holds() {
        let mut database = database_with_change();
        let id = database.insert_draft(&draft()).unwrap();

        database.hold_draft(id, 1, [248, 140], 10, 30).unwrap();
        database.hold_draft(id, 1, [248, 140], 10, 25).unwrap();

        assert_eq!(hold_count(&database, id), 2);
    }

    #[test]
    fn finishing_an_export_turns_the_draft_into_the_clip() {
        let mut database = database_with_change();
        let id = database.insert_draft(&draft()).unwrap();
        database.hold_draft(id, 1, [248, 140], 10, 30).unwrap();
        let boundaries = [
            NewBoundary {
                edge: "start",
                time: 50.0,
                offered: Some("{}".to_string()),
            },
            NewBoundary {
                edge: "end",
                time: 100.0,
                offered: None,
            },
        ];

        let done = database
            .finish_export(id, &finished(&clip("Example"), &boundaries))
            .unwrap();

        let found = database.clip(id).unwrap().unwrap();
        assert!(done);
        assert_eq!(found.clip, clip("Example"));
        assert_eq!(found.output_path.as_deref(), Some("/work/clip-1/Example"));
        let held: (i64, i64) = database
            .connection()
            .query_row(
                "SELECT MIN(sq_first), MAX(sq_last) FROM retention_holds WHERE clip_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(held, (10, 20));
        let stored = database.clip_boundaries(id).unwrap();
        assert_eq!(
            stored
                .iter()
                .map(|row| row.boundary.clone())
                .collect::<Vec<_>>(),
            boundaries
        );
        assert_eq!(stored[0].confirmed_at, 7);
    }

    #[test]
    fn an_exported_clip_is_not_finished_twice() {
        let mut database = database_with_change();
        let id = database.insert_draft(&draft()).unwrap();
        database
            .finish_export(id, &finished(&clip("Example"), &[]))
            .unwrap();

        let again = database
            .finish_export(id, &finished(&clip("Other"), &[]))
            .unwrap();

        assert!(!again);
        assert_eq!(database.clip(id).unwrap().unwrap().clip.name, "Example");
    }

    #[test]
    fn a_taken_name_leaves_the_draft_as_it_was() {
        let mut database = database_with_change();
        database.insert_clip(&clip("Example")).unwrap();
        let id = database.insert_draft(&draft()).unwrap();
        let boundary = [NewBoundary {
            edge: "start",
            time: 50.0,
            offered: None,
        }];

        assert!(
            database
                .finish_export(id, &finished(&clip("Example"), &boundary))
                .is_err()
        );

        let found = database.clip_status(id).unwrap().unwrap();
        assert_eq!(found.state, ClipState::Draft);
        assert!(database.clip_boundaries(id).unwrap().is_empty());
    }

    #[test]
    fn all_states_read_back() {
        for state in [ClipState::Draft, ClipState::Exported] {
            assert_eq!(ClipState::parse(state.as_str()), Some(state));
        }
    }
}
