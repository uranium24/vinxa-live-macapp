//! rusqlite + SQLCipher connection. The 32-byte key is passed in by the caller.
use super::{schema, search, Storage, StorageResult};
use crate::models::{Session, TranscriptSegment};
use rusqlite::{params, Connection, Error, Row};
use std::path::Path;
use zeroize::Zeroizing;

pub struct SqliteStorage {
    conn: Connection,
}

impl SqliteStorage {
    pub fn open(path: &Path, key: &[u8; 32]) -> StorageResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))?;
            }
        }
        restrict_permissions(path)?;
        let mut conn = Connection::open(path)?;

        let hex = Zeroizing::new(key.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let pragma = Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", hex.as_str()));
        conn.execute_batch(&pragma)?;
        // The first real read fails if the key is wrong.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;

        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA secure_delete = ON;
             PRAGMA temp_store = MEMORY;",
        )?;
        schema::migrate(&mut conn)?;
        Ok(Self { conn })
    }
}

/// Owner read/write only (0600) on macOS and Linux. No-op on Windows.
#[cfg(unix)]
fn restrict_permissions(path: &Path) -> StorageResult<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let io = |e: std::io::Error| Error::ToSqlConversionFailure(Box::new(e));
    let file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
        .map_err(io)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(io)
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> StorageResult<()> {
    Ok(())
}

pub(super) fn to_session(r: &Row) -> StorageResult<Session> {
    Ok(Session {
        id: r.get(0)?,
        title: r.get(1)?,
        started_at: r.get(2)?,
        duration_sec: r.get(3)?,
        summary: r.get(4)?,
    })
}

impl Storage for SqliteStorage {
    fn save_session(&self, title: &str, started_at: i64) -> StorageResult<i64> {
        self.conn.execute(
            "INSERT INTO sessions(title, started_at) VALUES (?1, ?2)",
            params![title, started_at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    fn save_segment(&self, session_id: i64, s: &TranscriptSegment) -> StorageResult<i64> {
        self.conn.execute(
            "INSERT INTO segments(session_id, speaker, language, text, start_ms, end_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![session_id, s.speaker, s.language, s.text, s.start_ms, s.end_ms],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    fn finish_session(
        &self,
        id: i64,
        duration_sec: i64,
        summary: Option<&str>,
    ) -> StorageResult<()> {
        let changed = self.conn.execute(
            "UPDATE sessions SET duration_sec = ?2, summary = ?3 WHERE id = ?1",
            params![id, duration_sec, summary],
        )?;
        if changed == 0 {
            return Err(Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    fn list_sessions(&self) -> StorageResult<Vec<Session>> {
        let mut st = self.conn.prepare(
            "SELECT id, title, started_at, duration_sec, summary
             FROM sessions ORDER BY started_at DESC",
        )?;
        let rows = st.query_map([], to_session)?;
        rows.collect()
    }

    fn load_segments(&self, session_id: i64) -> StorageResult<Vec<TranscriptSegment>> {
        let mut st = self.conn.prepare(
            "SELECT speaker, language, text, start_ms, end_ms
             FROM segments WHERE session_id = ?1 ORDER BY start_ms, id",
        )?;
        let rows = st.query_map([session_id], |r| {
            Ok(TranscriptSegment {
                speaker: r.get(0)?,
                language: r.get(1)?,
                text: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    fn relabel_segment(
        &self,
        session_id: i64,
        start_ms: i64,
        end_ms: i64,
        text: &str,
        new_speaker: &str,
    ) -> StorageResult<usize> {
        let changed = self.conn.execute(
            "UPDATE segments SET speaker = ?5
             WHERE id = (
               SELECT id FROM segments
               WHERE session_id = ?1 AND start_ms = ?2 AND end_ms = ?3 AND text = ?4
               ORDER BY id LIMIT 1
             )",
            params![session_id, start_ms, end_ms, text, new_speaker],
        )?;
        Ok(changed)
    }

    fn search_transcripts(&self, query: &str) -> StorageResult<Vec<Session>> {
        search::search(&self.conn, query)
    }

    fn delete_session(&self, id: i64) -> StorageResult<()> {
        // Segments cascade, and the delete trigger cleans the search index.
        self.conn
            .execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        Ok(())
    }
}
