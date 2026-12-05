use std::path::PathBuf;
use vinxa_live_lib::models::TranscriptSegment;
use vinxa_live_lib::storage::{SqliteStorage, Storage};

const KEY: [u8; 32] = [7; 32]; // dummy test key only

fn temp_db(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("vinxa-{name}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn seg(text: &str, start_ms: i64) -> TranscriptSegment {
    TranscriptSegment {
        speaker: "Me".into(),
        language: None,
        text: text.into(),
        start_ms,
        end_ms: start_ms + 1000,
    }
}

#[test]
fn save_load_search_delete() {
    let path = temp_db("crud");
    let db = SqliteStorage::open(&path, &KEY).unwrap();
    let id = db.save_session("Client call", 100).unwrap();
    db.save_segment(id, &seg("कल बैठक होगी", 2000)).unwrap();
    db.save_segment(id, &seg("Budget approved", 0)).unwrap();
    db.save_segment(id, &seg("la reunión es mañana, ok", 4000))
        .unwrap();
    db.finish_session(id, 5, Some("Approved")).unwrap();

    let segments = db.load_segments(id).unwrap();
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].text, "Budget approved");
    for q in ["budget", "बैठक", "reunión", "ok"] {
        assert_eq!(db.search_transcripts(q).unwrap().len(), 1, "{q}");
    }
    for q in ["", "zzzz", "\" OR (", "'; DROP TABLE sessions;--"] {
        assert!(db.search_transcripts(q).unwrap().is_empty(), "{q}");
    }
    db.delete_session(id).unwrap();
    assert!(db.list_sessions().unwrap().is_empty());
    assert!(db.load_segments(id).unwrap().is_empty());
    assert!(db.search_transcripts("budget").unwrap().is_empty());
    drop(db);
    let _ = std::fs::remove_file(path);
}

#[test]
fn data_is_encrypted_and_persists() {
    let path = temp_db("enc");
    SqliteStorage::open(&path, &KEY)
        .unwrap()
        .save_session("Secret", 1)
        .unwrap();
    assert!(SqliteStorage::open(&path, &[8; 32]).is_err());
    assert!(!std::fs::read(&path)
        .unwrap()
        .starts_with(b"SQLite format 3"));
    let db = SqliteStorage::open(&path, &KEY).unwrap();
    assert_eq!(db.list_sessions().unwrap()[0].title, "Secret");
    drop(db);
    let _ = std::fs::remove_file(path);
}

#[test]
fn rejects_bad_rows() {
    let path = temp_db("bad");
    let db = SqliteStorage::open(&path, &KEY).unwrap();
    assert!(db.save_segment(999, &seg("orphan", 0)).is_err());
    assert!(db.finish_session(999, 1, None).is_err());
    drop(db);
    let _ = std::fs::remove_file(path);
}

#[test]
fn relabels_segment_and_updates_fts() {
    let path = temp_db("relabel");
    let db = SqliteStorage::open(&path, &KEY).unwrap();
    let id = db.save_session("Dual speaker call", 200).unwrap();
    let s = seg("Please share the quarterly deck", 1000);
    db.save_segment(id, &s).unwrap();

    let updated = db
        .relabel_segment(id, s.start_ms, s.end_ms, &s.text, "Remote")
        .unwrap();
    assert_eq!(updated, 1);

    let loaded = db.load_segments(id).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].speaker, "Remote");

    // FTS trigger keeps speaker searchable after relabeling.
    assert_eq!(db.search_transcripts("Remote").unwrap().len(), 1);
    drop(db);
    let _ = std::fs::remove_file(path);
}
