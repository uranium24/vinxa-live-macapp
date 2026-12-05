//! Encrypted local session library.
pub mod keychain;
mod schema;
mod search;
mod sqlite;

pub use sqlite::SqliteStorage;

use crate::models::{Session, TranscriptSegment};

pub type StorageResult<T> = rusqlite::Result<T>;

pub trait Storage {
    fn save_session(&self, title: &str, started_at: i64) -> StorageResult<i64>;
    fn save_segment(&self, session_id: i64, segment: &TranscriptSegment) -> StorageResult<i64>;
    fn finish_session(&self, id: i64, duration_sec: i64, summary: Option<&str>) -> StorageResult<()>;
    fn list_sessions(&self) -> StorageResult<Vec<Session>>;
    fn load_segments(&self, session_id: i64) -> StorageResult<Vec<TranscriptSegment>>;
    fn relabel_segment(
        &self,
        session_id: i64,
        start_ms: i64,
        end_ms: i64,
        text: &str,
        new_speaker: &str,
    ) -> StorageResult<usize>;
    fn search_transcripts(&self, query: &str) -> StorageResult<Vec<Session>>;
    fn delete_session(&self, id: i64) -> StorageResult<()>;
}
