use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};

use crate::audio::{list_input_devices, AudioDeviceInfo, AudioSource, MicSource};
use crate::models::{Session, TranscriptSegment};
use crate::storage::{SqliteStorage, Storage};
use crate::whisper::worker::{emit_status, spawn_worker, WorkerParams};
use crate::whisper::{
    inspect_model_file, save_model_path_setting, start_background_load, ModelManager, ModelStatus,
};

pub struct DbState(pub Mutex<Result<SqliteStorage, String>>);

pub struct ActiveTranscription {
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
    session_id: i64,
    started_at: Instant,
}

pub struct TranscriptionState {
    active: Mutex<Option<ActiveTranscription>>,
}

impl TranscriptionState {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }
}

impl Default for TranscriptionState {
    fn default() -> Self {
        Self::new()
    }
}

fn with_db<T>(
    state: &State<'_, DbState>,
    op: impl FnOnce(&SqliteStorage) -> Result<T, rusqlite::Error>,
) -> Result<T, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "Database lock was poisoned".to_string())?;
    let storage = guard.as_ref().map_err(|e| e.clone())?;
    op(storage).map_err(|e| format!("Storage error: {e}"))
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub fn list_audio_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    list_input_devices()
}

#[tauri::command]
pub fn get_model_status(model_manager: State<'_, Arc<ModelManager>>) -> ModelStatus {
    model_manager.current_status()
}

#[tauri::command]
pub fn set_model_path(
    app: AppHandle,
    model_manager: State<'_, Arc<ModelManager>>,
    path: String,
) -> Result<ModelStatus, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Model file path cannot be empty.".to_string());
    }
    let pb = PathBuf::from(trimmed);
    let (_size, fmt) = inspect_model_file(&pb)?;
    if !fmt.is_loadable() {
        return Err(format!(
            "Unsupported model format ({}). whisper.cpp requires a ggml .bin or GGUF model file.",
            fmt.as_str()
        ));
    }

    save_model_path_setting(&app, &pb)?;
    start_background_load(app, Arc::clone(&*model_manager), pb);
    Ok(model_manager.current_status())
}

#[tauri::command]
pub async fn start_transcription(
    app: AppHandle,
    transcription: State<'_, TranscriptionState>,
    model_manager: State<'_, Arc<ModelManager>>,
    db: State<'_, DbState>,
    device_name: Option<String>,
    language: Option<String>,
) -> Result<i64, String> {
    {
        let guard = transcription
            .active
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        if guard.is_some() {
            return Err("Transcription is already running.".to_string());
        }
    }

    let status = model_manager.current_status();
    if status.status == "missing" {
        let msg = "Whisper large-v3-turbo model not found. Click \"Choose model file...\" or set VINXA_WHISPER_MODEL_PATH.".to_string();
        emit_status(&app, "error", Some(msg.clone()));
        return Err(msg);
    }

    if status.status == "loading" {
        emit_status(
            &app,
            "loading",
            Some("Loading large-v3-turbo model...".to_string()),
        );
    }

    let manager_clone = Arc::clone(&*model_manager);
    let ctx = tauri::async_runtime::spawn_blocking(move || manager_clone.wait_for_context())
        .await
        .map_err(|e| format!("Model load task failed: {e}"))?
        .map_err(|e| {
            emit_status(&app, "error", Some(e.clone()));
            e
        })?;

    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(128);
    let mut mic = MicSource::new(device_name);
    if let Err(err) = mic.start(tx) {
        emit_status(&app, "error", Some(err.clone()));
        return Err(err);
    }

    let started_unix = unix_now_secs();
    let title = "Live Session (large-v3-turbo)".to_string();
    let session_id = match with_db(&db, |s| s.save_session(&title, started_unix)) {
        Ok(id) => id,
        Err(err) => {
            let _ = mic.stop();
            emit_status(&app, "error", Some(err.clone()));
            return Err(err);
        }
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let session_started = Instant::now();
    let handle = match spawn_worker(WorkerParams {
        app: app.clone(),
        ctx,
        rx,
        source: Box::new(mic),
        session_id,
        language,
        stop_flag: Arc::clone(&stop_flag),
        session_started,
    }) {
        Ok(h) => h,
        Err(err) => {
            emit_status(&app, "error", Some(err.clone()));
            return Err(err);
        }
    };

    let mut guard = transcription
        .active
        .lock()
        .map_err(|_| "Transcription state lock poisoned".to_string())?;
    *guard = Some(ActiveTranscription {
        stop_flag,
        join_handle: Some(handle),
        session_id,
        started_at: session_started,
    });

    Ok(session_id)
}

#[tauri::command]
pub async fn stop_transcription(
    app: AppHandle,
    transcription: State<'_, TranscriptionState>,
    db: State<'_, DbState>,
) -> Result<(), String> {
    let active_opt = {
        let mut guard = transcription
            .active
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        guard.take()
    };

    let Some(mut active) = active_opt else {
        emit_status(&app, "idle", None);
        return Ok(());
    };

    active.stop_flag.store(true, Ordering::Relaxed);
    if let Some(handle) = active.join_handle.take() {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let _ = handle.join();
        })
        .await;
    }

    let duration_sec = active.started_at.elapsed().as_secs() as i64;
    with_db(&db, |s| {
        s.finish_session(active.session_id, duration_sec, None)
    })?;
    emit_status(&app, "idle", None);
    Ok(())
}

#[tauri::command]
pub fn list_sessions(db: State<'_, DbState>) -> Result<Vec<Session>, String> {
    with_db(&db, |s| s.list_sessions())
}

#[tauri::command]
pub fn load_segments(
    db: State<'_, DbState>,
    session_id: i64,
) -> Result<Vec<TranscriptSegment>, String> {
    with_db(&db, |s| s.load_segments(session_id))
}

#[tauri::command]
pub fn search_transcripts(db: State<'_, DbState>, query: String) -> Result<Vec<Session>, String> {
    with_db(&db, |s| s.search_transcripts(&query))
}

#[tauri::command]
pub fn delete_session(db: State<'_, DbState>, session_id: i64) -> Result<(), String> {
    with_db(&db, |s| s.delete_session(session_id))
}

const MOCK_CONVERSATION: [(&str, &str); 5] = [
    (
        "Speaker 1 (Client)",
        "Hi, thanks for joining today. We want to streamline our client onboarding workflow.",
    ),
    (
        "Speaker 2 (Consultant)",
        "Happy to help! Where are you seeing the biggest manual bottlenecks right now?",
    ),
    (
        "Speaker 1 (Client)",
        "Mostly in document verification and copying intake notes into our CRM.",
    ),
    (
        "Speaker 2 (Consultant)",
        "Got it. We can automate that handoff and cut manual review time significantly.",
    ),
    (
        "Speaker 1 (Client)",
        "That sounds great. What would the timeline look like for a Phase 1 rollout?",
    ),
];

/// Simulates a live transcription capture pipeline by emitting 5 mock
/// `transcript-segment` events spaced 2 seconds apart.
#[tauri::command]
pub fn start_mock_capture(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        for (idx, (speaker, text)) in MOCK_CONVERSATION.iter().enumerate() {
            tokio::time::sleep(Duration::from_secs(2)).await;

            let start_ms = (idx as i64) * 2000;
            let segment = TranscriptSegment {
                speaker: (*speaker).to_string(),
                language: Some("en".to_string()),
                text: (*text).to_string(),
                start_ms,
                end_ms: start_ms + 2000,
            };

            if let Err(err) = app.emit("transcript-segment", segment) {
                eprintln!("Failed to emit transcript-segment: {err}");
            }
        }

        if let Err(err) = app.emit("mock-capture-finished", ()) {
            eprintln!("Failed to emit mock-capture-finished: {err}");
        }
    });
}
