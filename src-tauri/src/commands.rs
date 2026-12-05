use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio::{
    list_input_devices, AudioDeviceInfo, AudioSource, MicSource, SourceKind, TaggedAudioChunk,
};
use crate::models::{Session, TranscriptSegment};
use crate::shortcuts::{ShortcutManager, ShortcutStatus};
use crate::storage::{SqliteStorage, Storage};
use crate::whisper::worker::{spawn_worker, WorkerParams};
use crate::whisper::{
    inspect_model_file, save_model_path_setting, start_background_load, ModelManager, ModelStatus,
};

pub struct DbState(pub Mutex<Result<SqliteStorage, String>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptionPhase {
    Idle,
    Loading,
    Listening,
    Paused,
    Stopping,
}

impl TranscriptionPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Loading => "loading",
            Self::Listening => "listening",
            Self::Paused => "paused",
            Self::Stopping => "stopping",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionStateEvent {
    pub state: String,
    pub session_id: Option<i64>,
    pub elapsed_ms: u64,
    pub has_remote: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SegmentRelabeledEvent {
    pub session_id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub speaker: String,
}

struct ActiveWorker {
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
    session_id: i64,
}

struct StateInner {
    phase: TranscriptionPhase,
    accumulated_ms: u64,
    active_since: Option<Instant>,
    worker: Option<ActiveWorker>,
    last_message: Option<String>,
    pref_device_name: Option<String>,
    pref_remote_device_name: Option<String>,
    pref_remote_label: String,
    pref_language: Option<String>,
}

pub struct TranscriptionState {
    inner: Mutex<StateInner>,
}

impl TranscriptionState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(StateInner {
                phase: TranscriptionPhase::Idle,
                accumulated_ms: 0,
                active_since: None,
                worker: None,
                last_message: None,
                pref_device_name: None,
                pref_remote_device_name: None,
                pref_remote_label: "Remote".to_string(),
                pref_language: None,
            }),
        }
    }

    pub fn snapshot(&self) -> TranscriptionStateEvent {
        let guard = self.inner.lock().expect("transcription state lock");
        let running_ms = guard
            .active_since
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        TranscriptionStateEvent {
            state: guard.phase.as_str().to_string(),
            session_id: guard.worker.as_ref().map(|w| w.session_id),
            elapsed_ms: guard.accumulated_ms + running_ms,
            has_remote: guard.pref_remote_device_name.is_some(),
            message: guard.last_message.clone(),
        }
    }
}

impl Default for TranscriptionState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn emit_transcription_state(app: &AppHandle, state: &TranscriptionState) {
    let payload = state.snapshot();
    let _ = app.emit("transcription-state", &payload);
    // Keep compatibility with any listener watching transcription-status
    let _ = app.emit(
        "transcription-status",
        crate::whisper::worker::TranscriptionStatusPayload {
            state: payload.state,
            message: payload.message,
        },
    );
}

fn with_db<T>(
    state: &DbState,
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
pub fn hide_overlay(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overlay") {
        window
            .hide()
            .map_err(|e| format!("Failed to hide overlay window: {e}"))?;
    }
    Ok(())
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
pub fn get_transcription_state(
    transcription: State<'_, Arc<TranscriptionState>>,
) -> TranscriptionStateEvent {
    transcription.snapshot()
}

#[tauri::command]
pub fn set_capture_preferences(
    app: AppHandle,
    transcription: State<'_, Arc<TranscriptionState>>,
    device_name: Option<String>,
    remote_device_name: Option<String>,
    remote_label: Option<String>,
    language: Option<String>,
) {
    if let Ok(mut guard) = transcription.inner.lock() {
        guard.pref_device_name = device_name.filter(|s| !s.trim().is_empty());
        guard.pref_remote_device_name = remote_device_name.filter(|s| !s.trim().is_empty());
        if let Some(label) = remote_label.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            guard.pref_remote_label = label;
        } else if guard.pref_remote_label.is_empty() {
            guard.pref_remote_label = "Remote".to_string();
        }
        guard.pref_language = language.filter(|s| !s.trim().is_empty() && s != "auto");
    }
    emit_transcription_state(&app, &transcription);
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
pub fn get_shortcut_statuses(
    shortcuts: State<'_, Arc<ShortcutManager>>,
) -> Vec<ShortcutStatus> {
    shortcuts.statuses()
}

#[tauri::command]
pub fn update_shortcut(
    app: AppHandle,
    shortcuts: State<'_, Arc<ShortcutManager>>,
    id: String,
    shortcut: String,
) -> Result<Vec<ShortcutStatus>, String> {
    shortcuts.update_binding(&app, &id, &shortcut)
}

#[tauri::command]
pub fn reset_shortcuts(
    app: AppHandle,
    shortcuts: State<'_, Arc<ShortcutManager>>,
) -> Vec<ShortcutStatus> {
    shortcuts.reset_defaults(&app)
}

pub async fn do_start_transcription(
    app: AppHandle,
    device_name: Option<String>,
    remote_device_name: Option<String>,
    remote_label: Option<String>,
    language: Option<String>,
) -> Result<i64, String> {
    let transcription = app.state::<Arc<TranscriptionState>>().inner().clone();
    let model_manager = app.state::<Arc<ModelManager>>().inner().clone();
    let db = app.state::<DbState>();

    let (eff_device, eff_remote_device, eff_remote_label, eff_language) = {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        // Invalid transition (Start while not Idle): ignore cleanly without error.
        if guard.phase != TranscriptionPhase::Idle {
            return Ok(guard.worker.as_ref().map(|w| w.session_id).unwrap_or(0));
        }
        if let Some(d) = device_name {
            guard.pref_device_name = if d.trim().is_empty() { None } else { Some(d) };
        }
        if let Some(rd) = remote_device_name {
            guard.pref_remote_device_name = if rd.trim().is_empty() { None } else { Some(rd) };
        }
        if let Some(rl) = remote_label {
            let trimmed = rl.trim();
            if !trimmed.is_empty() {
                guard.pref_remote_label = trimmed.to_string();
            }
        }
        if let Some(l) = language {
            guard.pref_language = if l.trim().is_empty() || l == "auto" {
                None
            } else {
                Some(l)
            };
        }
        guard.phase = TranscriptionPhase::Loading;
        guard.accumulated_ms = 0;
        guard.active_since = None;
        guard.last_message = Some("Preparing Whisper model...".to_string());
        (
            guard.pref_device_name.clone(),
            guard.pref_remote_device_name.clone(),
            guard.pref_remote_label.clone(),
            guard.pref_language.clone(),
        )
    };

    emit_transcription_state(&app, &transcription);

    let reset_idle_with_error = |msg: String| {
        if let Ok(mut guard) = transcription.inner.lock() {
            guard.phase = TranscriptionPhase::Idle;
            guard.accumulated_ms = 0;
            guard.active_since = None;
            guard.last_message = Some(msg);
        }
        emit_transcription_state(&app, &transcription);
    };

    let status = model_manager.current_status();
    if status.status == "missing" {
        let msg = "Whisper large-v3-turbo model not found. Click \"Choose model file...\" or set VINXA_WHISPER_MODEL_PATH.".to_string();
        reset_idle_with_error(msg.clone());
        return Err(msg);
    }

    let manager_clone = Arc::clone(&model_manager);
    let ctx = match tauri::async_runtime::spawn_blocking(move || manager_clone.wait_for_context())
        .await
    {
        Ok(Ok(ctx)) => ctx,
        Ok(Err(err)) => {
            reset_idle_with_error(err.clone());
            return Err(err);
        }
        Err(err) => {
            let msg = format!("Model load task failed: {err}");
            reset_idle_with_error(msg.clone());
            return Err(msg);
        }
    };

    let (tx, rx) = mpsc::sync_channel::<TaggedAudioChunk>(256);
    let mut sources: Vec<Box<dyn AudioSource>> = Vec::new();

    let mut mic = MicSource::new(eff_device, SourceKind::Mic, "Me");
    if let Err(err) = mic.start(tx.clone()) {
        reset_idle_with_error(err.clone());
        return Err(err);
    }
    sources.push(Box::new(mic));

    let has_remote = eff_remote_device.is_some();
    if let Some(remote_dev) = eff_remote_device {
        let mut remote = MicSource::new(Some(remote_dev), SourceKind::Remote, eff_remote_label);
        if let Err(err) = remote.start(tx) {
            for s in &mut sources {
                let _ = s.stop();
            }
            reset_idle_with_error(err.clone());
            return Err(err);
        }
        sources.push(Box::new(remote));
    } else {
        drop(tx);
    }

    let started_unix = unix_now_secs();
    let title = "Live Session (large-v3-turbo)".to_string();
    let session_id = match with_db(&db, |s| s.save_session(&title, started_unix)) {
        Ok(id) => id,
        Err(err) => {
            for s in &mut sources {
                let _ = s.stop();
            }
            reset_idle_with_error(err.clone());
            return Err(err);
        }
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let pause_flag = Arc::new(AtomicBool::new(false));
    let session_started = Instant::now();

    let handle = match spawn_worker(WorkerParams {
        app: app.clone(),
        ctx,
        rx,
        sources,
        has_remote,
        session_id,
        language: eff_language,
        stop_flag: Arc::clone(&stop_flag),
        pause_flag: Arc::clone(&pause_flag),
        session_started,
    }) {
        Ok(h) => h,
        Err(err) => {
            reset_idle_with_error(err.clone());
            return Err(err);
        }
    };

    {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        guard.phase = TranscriptionPhase::Listening;
        guard.accumulated_ms = 0;
        guard.active_since = Some(Instant::now());
        guard.last_message = None;
        guard.worker = Some(ActiveWorker {
            stop_flag,
            pause_flag,
            join_handle: Some(handle),
            session_id,
        });
    }

    emit_transcription_state(&app, &transcription);
    Ok(session_id)
}

pub fn do_pause_transcription(app: &AppHandle) -> Result<(), String> {
    let transcription = app.state::<Arc<TranscriptionState>>().inner().clone();
    {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        if guard.phase != TranscriptionPhase::Listening {
            return Ok(());
        }
        if let Some(started) = guard.active_since.take() {
            guard.accumulated_ms += started.elapsed().as_millis() as u64;
        }
        if let Some(w) = &guard.worker {
            w.pause_flag.store(true, Ordering::Relaxed);
        }
        guard.phase = TranscriptionPhase::Paused;
        guard.last_message = Some("Paused".to_string());
    }
    emit_transcription_state(app, &transcription);
    Ok(())
}

pub fn do_resume_transcription(app: &AppHandle) -> Result<(), String> {
    let transcription = app.state::<Arc<TranscriptionState>>().inner().clone();
    {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        if guard.phase != TranscriptionPhase::Paused {
            return Ok(());
        }
        if let Some(w) = &guard.worker {
            w.pause_flag.store(false, Ordering::Relaxed);
        }
        guard.active_since = Some(Instant::now());
        guard.phase = TranscriptionPhase::Listening;
        guard.last_message = None;
    }
    emit_transcription_state(app, &transcription);
    Ok(())
}

pub fn do_toggle_pause(app: &AppHandle) -> Result<(), String> {
    let transcription = app.state::<Arc<TranscriptionState>>().inner().clone();
    let phase = {
        let guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        guard.phase
    };
    match phase {
        TranscriptionPhase::Listening => do_pause_transcription(app),
        TranscriptionPhase::Paused => do_resume_transcription(app),
        _ => Ok(()),
    }
}

pub async fn do_stop_transcription(app: AppHandle) -> Result<(), String> {
    let transcription = app.state::<Arc<TranscriptionState>>().inner().clone();
    let db = app.state::<DbState>();

    let (worker_opt, total_ms) = {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        if guard.phase != TranscriptionPhase::Listening && guard.phase != TranscriptionPhase::Paused
        {
            return Ok(());
        }
        if let Some(started) = guard.active_since.take() {
            guard.accumulated_ms += started.elapsed().as_millis() as u64;
        }
        guard.phase = TranscriptionPhase::Stopping;
        guard.last_message = Some("Saving session...".to_string());
        (guard.worker.take(), guard.accumulated_ms)
    };

    emit_transcription_state(&app, &transcription);

    if let Some(mut worker) = worker_opt {
        worker.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = worker.join_handle.take() {
            let _ = tauri::async_runtime::spawn_blocking(move || {
                let _ = handle.join();
            })
            .await;
        }

        let duration_sec = (total_ms / 1000) as i64;
        with_db(&db, |s| {
            s.finish_session(worker.session_id, duration_sec, None)
        })?;
    }

    {
        let mut guard = transcription
            .inner
            .lock()
            .map_err(|_| "Transcription state lock poisoned".to_string())?;
        guard.phase = TranscriptionPhase::Idle;
        guard.accumulated_ms = 0;
        guard.active_since = None;
        guard.last_message = None;
    }

    emit_transcription_state(&app, &transcription);
    Ok(())
}

#[tauri::command]
pub async fn start_transcription(
    app: AppHandle,
    device_name: Option<String>,
    remote_device_name: Option<String>,
    remote_label: Option<String>,
    language: Option<String>,
) -> Result<i64, String> {
    do_start_transcription(
        app,
        device_name,
        remote_device_name,
        remote_label,
        language,
    )
    .await
}

#[tauri::command]
pub fn pause_transcription(app: AppHandle) -> Result<(), String> {
    do_pause_transcription(&app)
}

#[tauri::command]
pub fn resume_transcription(app: AppHandle) -> Result<(), String> {
    do_resume_transcription(&app)
}

#[tauri::command]
pub async fn stop_transcription(app: AppHandle) -> Result<(), String> {
    do_stop_transcription(app).await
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

#[tauri::command]
pub fn relabel_segment(
    app: AppHandle,
    db: State<'_, DbState>,
    session_id: i64,
    start_ms: i64,
    end_ms: i64,
    text: String,
    new_speaker: String,
) -> Result<(), String> {
    let trimmed = new_speaker.trim();
    if trimmed.is_empty() {
        return Err("Speaker label cannot be empty.".to_string());
    }
    with_db(&db, |s| {
        s.relabel_segment(session_id, start_ms, end_ms, &text, trimmed)
    })?;
    let _ = app.emit(
        "segment-relabeled",
        SegmentRelabeledEvent {
            session_id,
            start_ms,
            end_ms,
            text,
            speaker: trimmed.to_string(),
        },
    );
    Ok(())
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
