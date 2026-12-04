//! Background Whisper rolling-window worker tuned for large-v3-turbo.
use crate::audio::{AudioSource, TARGET_SAMPLE_RATE};
use crate::commands::DbState;
use crate::models::TranscriptSegment;
use crate::storage::Storage;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext};

const VAD_RMS_THRESHOLD: f32 = 0.012;
const PREROLL_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 300 / 1000; // 300 ms
const MIN_INFER_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 800 / 1000; // 800 ms
const PARTIAL_STEP_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 1200 / 1000; // 1.2 s step
const PAUSE_SILENCE_MS: usize = 750;
const MAX_UTTERANCE_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 15; // 15 s cap
const LEVEL_EMIT_INTERVAL: Duration = Duration::from_millis(80);
const FALLING_BEHIND_THRESHOLD: Duration = Duration::from_millis(1800);
const CAUGHT_UP_THRESHOLD: Duration = Duration::from_millis(1300);

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionStatusPayload {
    pub state: String,
    pub message: Option<String>,
}

pub struct WorkerParams {
    pub app: AppHandle,
    pub ctx: Arc<WhisperContext>,
    pub rx: Receiver<Vec<f32>>,
    pub source: Box<dyn AudioSource>,
    pub session_id: i64,
    pub language: Option<String>,
    pub stop_flag: Arc<AtomicBool>,
    pub session_started: Instant,
}

struct InferenceJob {
    audio: Vec<f32>,
    start_ms: i64,
    end_ms: i64,
    is_final: bool,
}

#[derive(Default)]
struct InferenceQueue {
    finals: VecDeque<InferenceJob>,
    latest_partial: Option<InferenceJob>,
    dropped_partial: bool,
    closed: bool,
}

pub fn emit_status(app: &AppHandle, state: &str, message: Option<String>) {
    let _ = app.emit(
        "transcription-status",
        TranscriptionStatusPayload {
            state: state.to_string(),
            message,
        },
    );
}

pub fn spawn_worker(params: WorkerParams) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("vinxa-vad-collector".into())
        .spawn(move || run_collector(params))
        .map_err(|e| format!("Failed to spawn Whisper collector thread: {e}"))
}

fn run_collector(mut params: WorkerParams) {
    emit_status(&params.app, "listening", None);
    let _ = params.app.emit("falling-behind", false);

    let queue = Arc::new((Mutex::new(InferenceQueue::default()), Condvar::new()));
    let infer_handle = spawn_inference_thread(
        params.app.clone(),
        Arc::clone(&params.ctx),
        params.session_id,
        params.language.clone(),
        Arc::clone(&queue),
    );

    let mut preroll: VecDeque<f32> = VecDeque::with_capacity(PREROLL_SAMPLES + 2048);
    let mut utterance: Vec<f32> = Vec::new();
    let mut speaking = false;
    let mut utterance_start_ms: i64 = 0;
    let mut silence_samples: usize = 0;
    let mut samples_since_partial: usize = 0;
    let mut last_level_emit = Instant::now();
    let pause_silence_samples = (TARGET_SAMPLE_RATE as usize) * PAUSE_SILENCE_MS / 1000;

    loop {
        if params.stop_flag.load(Ordering::Relaxed) {
            break;
        }

        match params.rx.recv_timeout(Duration::from_millis(60)) {
            Ok(chunk) => {
                if chunk.is_empty() {
                    continue;
                }

                let rms = compute_rms(&chunk);
                if last_level_emit.elapsed() >= LEVEL_EMIT_INTERVAL {
                    let meter = (rms * 10.0).clamp(0.0, 1.0);
                    let _ = params.app.emit("audio-level", meter);
                    last_level_emit = Instant::now();
                }

                let is_speech = rms >= VAD_RMS_THRESHOLD;

                if !speaking {
                    push_preroll(&mut preroll, &chunk);
                    if is_speech {
                        speaking = true;
                        silence_samples = 0;
                        samples_since_partial = 0;
                        let now_ms = params.session_started.elapsed().as_millis() as i64;
                        let preroll_ms =
                            (preroll.len() as i64 * 1000) / (TARGET_SAMPLE_RATE as i64);
                        utterance_start_ms = (now_ms - preroll_ms).max(0);
                        utterance.clear();
                        utterance.extend(preroll.iter().copied());
                        preroll.clear();
                    }
                    continue;
                }

                utterance.extend_from_slice(&chunk);
                samples_since_partial += chunk.len();

                if is_speech {
                    silence_samples = 0;
                } else {
                    silence_samples += chunk.len();
                }

                let reached_pause = silence_samples >= pause_silence_samples;
                let reached_cap = utterance.len() >= MAX_UTTERANCE_SAMPLES;

                if reached_pause || reached_cap {
                    let end_ms = params.session_started.elapsed().as_millis() as i64;
                    let keep_len = if reached_pause {
                        let trim_tail =
                            silence_samples.saturating_sub(TARGET_SAMPLE_RATE as usize / 5);
                        utterance.len().saturating_sub(trim_tail)
                    } else {
                        utterance.len()
                    };

                    if keep_len >= MIN_INFER_SAMPLES {
                        enqueue_job(
                            &queue,
                            InferenceJob {
                                audio: utterance[..keep_len].to_vec(),
                                start_ms: utterance_start_ms,
                                end_ms: end_ms.max(utterance_start_ms + 100),
                                is_final: true,
                            },
                        );
                    }

                    utterance.clear();
                    speaking = false;
                    silence_samples = 0;
                    samples_since_partial = 0;
                } else if utterance.len() >= MIN_INFER_SAMPLES
                    && samples_since_partial >= PARTIAL_STEP_SAMPLES
                {
                    samples_since_partial = 0;
                    let end_ms = params.session_started.elapsed().as_millis() as i64;
                    enqueue_job(
                        &queue,
                        InferenceJob {
                            audio: utterance.clone(),
                            start_ms: utterance_start_ms,
                            end_ms: end_ms.max(utterance_start_ms + 100),
                            is_final: false,
                        },
                    );
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    let _ = params.source.stop();
    while let Ok(chunk) = params.rx.try_recv() {
        if speaking {
            utterance.extend_from_slice(&chunk);
        }
    }

    if speaking && utterance.len() >= MIN_INFER_SAMPLES {
        let end_ms = params.session_started.elapsed().as_millis() as i64;
        enqueue_job(
            &queue,
            InferenceJob {
                audio: utterance,
                start_ms: utterance_start_ms,
                end_ms: end_ms.max(utterance_start_ms + 100),
                is_final: true,
            },
        );
    }

    {
        let (lock, cvar) = &*queue;
        let mut guard = lock.lock().expect("inference queue lock");
        guard.closed = true;
        cvar.notify_all();
    }

    if let Ok(handle) = infer_handle {
        let _ = handle.join();
    }

    let _ = params.app.emit("falling-behind", false);
    let _ = params.app.emit("audio-level", 0.0_f32);
    emit_status(&params.app, "idle", None);
}

fn enqueue_job(queue: &Arc<(Mutex<InferenceQueue>, Condvar)>, job: InferenceJob) {
    let (lock, cvar) = &**queue;
    let mut guard = lock.lock().expect("inference queue lock");
    if job.is_final {
        // Clear any stale partial for this completed utterance.
        guard.latest_partial = None;
        guard.finals.push_back(job);
    } else {
        // Latest-wins overwrite prevents backlog buildup when inference lags.
        if guard.latest_partial.is_some() {
            guard.dropped_partial = true;
        }
        guard.latest_partial = Some(job);
    }
    cvar.notify_one();
}

fn spawn_inference_thread(
    app: AppHandle,
    ctx: Arc<WhisperContext>,
    session_id: i64,
    language: Option<String>,
    queue: Arc<(Mutex<InferenceQueue>, Condvar)>,
) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("vinxa-whisper-infer".into())
        .spawn(move || {
            let mut state = match ctx.create_state() {
                Ok(s) => s,
                Err(err) => {
                    emit_status(
                        &app,
                        "error",
                        Some(format!("Failed to initialize Whisper state: {err}")),
                    );
                    return;
                }
            };

            let mut lagging = false;

            loop {
                let (job, dropped_before) = {
                    let (lock, cvar) = &*queue;
                    let mut guard = lock.lock().expect("inference queue lock");
                    while guard.finals.is_empty()
                        && guard.latest_partial.is_none()
                        && !guard.closed
                    {
                        guard = cvar.wait(guard).expect("inference queue wait");
                    }

                    let dropped = guard.dropped_partial;
                    guard.dropped_partial = false;

                    if let Some(final_job) = guard.finals.pop_front() {
                        (final_job, dropped)
                    } else if let Some(partial_job) = guard.latest_partial.take() {
                        (partial_job, dropped)
                    } else {
                        break; // closed and empty
                    }
                };

                let infer_start = Instant::now();
                let seg_opt = infer_segment(
                    &mut state,
                    &job.audio,
                    language.as_deref(),
                    job.start_ms,
                    job.end_ms,
                );
                let elapsed = infer_start.elapsed();

                let now_lagging = dropped_before || elapsed > FALLING_BEHIND_THRESHOLD;
                if now_lagging && !lagging {
                    lagging = true;
                    let _ = app.emit("falling-behind", true);
                } else if !now_lagging && lagging && elapsed <= CAUGHT_UP_THRESHOLD {
                    lagging = false;
                    let _ = app.emit("falling-behind", false);
                }

                if let Some(seg) = seg_opt {
                    if job.is_final {
                        save_and_emit_final(&app, session_id, seg);
                    } else {
                        let _ = app.emit("transcript-partial", seg);
                    }
                }
            }
        })
        .map_err(|e| format!("Failed to spawn Whisper inference thread: {e}"))
}

fn push_preroll(preroll: &mut VecDeque<f32>, chunk: &[f32]) {
    for &sample in chunk {
        if preroll.len() >= PREROLL_SAMPLES {
            preroll.pop_front();
        }
        preroll.push_back(sample);
    }
}

fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / (samples.len() as f32)).sqrt()
}

fn infer_segment(
    state: &mut whisper_rs::WhisperState,
    audio: &[f32],
    language: Option<&str>,
    start_ms: i64,
    end_ms: i64,
) -> Option<TranscriptSegment> {
    let mut full_params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    full_params.set_translate(false);
    full_params.set_print_special(false);
    full_params.set_print_progress(false);
    full_params.set_print_realtime(false);
    full_params.set_print_timestamps(false);
    full_params.set_no_context(true);
    full_params.set_suppress_blank(true);
    full_params.set_suppress_nst(true);

    let threads = std::thread::available_parallelism()
        .map(|n| n.get().min(6) as i32)
        .unwrap_or(4);
    full_params.set_n_threads(threads);

    match language
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "auto")
    {
        Some(lang) => full_params.set_language(Some(lang)),
        None => full_params.set_language(None),
    }

    if state.full(full_params, audio).is_err() {
        return None;
    }

    let mut text = String::new();
    for segment in state.as_iter() {
        if let Ok(s) = segment.to_str_lossy() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(trimmed);
            }
        }
    }

    let cleaned = clean_whisper_text(&text)?;
    let lang_id = state.full_lang_id_from_state();
    let detected_lang = whisper_rs::get_lang_str(lang_id).map(|s| s.to_string());

    Some(TranscriptSegment {
        speaker: "Me".to_string(),
        language: detected_lang,
        text: cleaned,
        start_ms,
        end_ms,
    })
}

fn clean_whisper_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if lower == "[blank_audio]"
        || lower == "(blank audio)"
        || lower == "[silence]"
        || lower == "[music]"
        || lower == "(music)"
        || (trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() < 32)
        || (trimmed.starts_with('(') && trimmed.ends_with(')') && trimmed.len() < 32)
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn save_and_emit_final(app: &AppHandle, session_id: i64, segment: TranscriptSegment) {
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(guard) = db.0.lock() {
            if let Ok(storage) = guard.as_ref() {
                if let Err(err) = storage.save_segment(session_id, &segment) {
                    eprintln!("Failed to save transcript segment: {err}");
                }
            }
        }
    }
    let _ = app.emit("transcript-segment", segment);
}
