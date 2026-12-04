//! Versioned migrations, tracked with PRAGMA user_version.
use rusqlite::{Connection, Result};

const V1: &str = "
CREATE TABLE sessions (
  id           INTEGER PRIMARY KEY,
  title        TEXT    NOT NULL,
  started_at   INTEGER NOT NULL,             -- unix seconds, UTC
  duration_sec INTEGER NOT NULL DEFAULT 0,
  summary      TEXT
);
CREATE TABLE segments (
  id         INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  speaker    TEXT    NOT NULL,
  language   TEXT,
  text       TEXT    NOT NULL,
  start_ms   INTEGER NOT NULL,
  end_ms     INTEGER NOT NULL CHECK (end_ms >= start_ms)
);
CREATE INDEX idx_segments_session ON segments(session_id, start_ms);
CREATE VIRTUAL TABLE transcript_fts USING fts5(
  speaker, text, content='segments', content_rowid='id', tokenize='trigram'
);
INSERT INTO transcript_fts(transcript_fts, rank) VALUES ('secure-delete', 1);
CREATE TRIGGER segments_ai AFTER INSERT ON segments BEGIN
  INSERT INTO transcript_fts(rowid, speaker, text) VALUES (new.id, new.speaker, new.text);
END;
CREATE TRIGGER segments_ad AFTER DELETE ON segments BEGIN
  INSERT INTO transcript_fts(transcript_fts, rowid, speaker, text)
  VALUES ('delete', old.id, old.speaker, old.text);
END;
CREATE TRIGGER segments_au AFTER UPDATE ON segments BEGIN
  INSERT INTO transcript_fts(transcript_fts, rowid, speaker, text)
  VALUES ('delete', old.id, old.speaker, old.text);
  INSERT INTO transcript_fts(rowid, speaker, text) VALUES (new.id, new.speaker, new.text);
END;
PRAGMA user_version = 1;
";

/// To change the schema later, add V2 and a `if version < 2` block. Never edit V1.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(V1)?;
        tx.commit()?;
    }
    Ok(())
}
