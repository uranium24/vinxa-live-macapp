//! Full-text search over transcripts.
use super::{sqlite::to_session, StorageResult};
use crate::models::Session;
use rusqlite::Connection;

/// FTS5 MATCH for 3+ characters, ranked by best segment.
/// Shorter queries fall back to a plain substring scan (trigram cannot match them).
pub fn search(conn: &Connection, query: &str) -> StorageResult<Vec<Session>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let (sql, arg) = if q.chars().count() >= 3 {
        // Quoted so user input is treated as text, not FTS5 syntax.
        (
            "WITH hits AS MATERIALIZED (
               SELECT rowid AS id, rank AS score FROM transcript_fts WHERE transcript_fts MATCH ?1
             )
             SELECT s.id, s.title, s.started_at, s.duration_sec, s.summary
             FROM hits
             JOIN segments g ON g.id = hits.id
             JOIN sessions s ON s.id = g.session_id
             GROUP BY s.id
             ORDER BY min(hits.score), s.started_at DESC
             LIMIT 50",
            format!("\"{}\"", q.replace('"', "\"\"")),
        )
    } else {
        (
            "SELECT s.id, s.title, s.started_at, s.duration_sec, s.summary
             FROM sessions s
             WHERE EXISTS (SELECT 1 FROM segments g
                           WHERE g.session_id = s.id AND instr(lower(g.text), lower(?1)) > 0)
             ORDER BY s.started_at DESC
             LIMIT 50",
            q.to_string(),
        )
    };
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([arg], to_session)?;
    rows.collect()
}
