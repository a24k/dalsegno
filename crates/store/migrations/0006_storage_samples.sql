-- What each sweep removed and what it left on disk (NFR-4). Kept without a retention rule.
CREATE TABLE sweeps (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  removed_fragments INTEGER NOT NULL,
  removed_bytes INTEGER NOT NULL,
  free_bytes INTEGER
);

CREATE TABLE storage_samples (
  stream_id INTEGER NOT NULL REFERENCES streams(id),
  sweep_id INTEGER NOT NULL REFERENCES sweeps(id),
  itag INTEGER NOT NULL,
  held_fragments INTEGER NOT NULL,
  held_bytes INTEGER NOT NULL,
  version_fragments INTEGER NOT NULL,
  version_bytes INTEGER NOT NULL,
  unheld_fragments INTEGER NOT NULL,
  unheld_bytes INTEGER NOT NULL,
  PRIMARY KEY (stream_id, sweep_id, itag)
) WITHOUT ROWID;
