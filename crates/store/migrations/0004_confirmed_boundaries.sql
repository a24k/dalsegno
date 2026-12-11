-- Each boundary a person confirmed at export, with the candidates offered for it, kept as a
-- known answer for the evaluation harness (FR-E14, FR-N9).
CREATE TABLE confirmed_boundaries (
  id INTEGER PRIMARY KEY,
  clip_id INTEGER NOT NULL REFERENCES clips(id),
  edge TEXT NOT NULL CHECK (edge IN ('start','end')),
  time REAL NOT NULL,                 -- stream time chosen
  offered TEXT,                       -- JSON report of the candidates shown, when there was one
  confirmed_at INTEGER NOT NULL,
  UNIQUE (clip_id, edge)
);
