//! Background Whisper rolling-window worker with source tagging, serialized model
//! inference, and mic-bleed suppression.
use crate::audio::{AudioSource, SourceKind, TaggedAudioChunk, TARGET_SAMPLE_RATE};
use crate::commands::DbState;
use crate::models::TranscriptSegment;
use crate::storage::Storage;
use serde::Serialize;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext};

pub const MIC_VAD_RMS_THRESHOLD: f32 = 0.012;
pub const MIC_VAD_RMS_THRESHOLD_DURING_REMOTE: f32 = 0.032;
pub const REMOTE_SPEECH_RMS_THRESHOLD: f32 = 0.012;
pub const REMOTE_SPEECH_HOLD_MS: u64 = 600;
pub const BLEED_TIME_OVERLAP_TOLERANCE_MS: i64 = 1_500;
pub const BLEED_SIMILARITY_THRESHOLD: f32 = 0.65;

const PREROLL_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 300 / 1000; // 300 ms
const MIN_INFER_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 800 / 1000; // 800 ms
const PARTIAL_STEP_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 1200 / 1000; // 1.2 s step
const PAUSE_SILENCE_MS: usize = 750;
const MAX_UTTERANCE_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * 15; // 15 s cap
const LEVEL_EMIT_INTERVAL: Duration = Duration::from_millis(80);
const FALLING_BEHIND_THRESHOLD: Duration = Duration::from_millis(1800);
const CAUGHT_UP_THRESHOLD: Duration = Duration::from_millis(1300);
const RECENT_REMOTE_HISTORY: usize = 24;

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionStatusPayload {
    pub state: String,
    pub message: Option<String>,
}

pub struct WorkerParams {
    pub app: AppHandle,
    pub ctx: Arc<WhisperContext>,
    pub rx: Receiver<TaggedAudioChunk>,
    pub sources: Vec<Box<dyn AudioSource>>,
    pub has_remote: bool,
    pub session_id: i64,
    pub language: Option<String>,
    pub stop_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,
    pub session_started: Instant,
}

struct InferenceJob {
    source: SourceKind,
    speaker: String,
    audio: Vec<f32>,
    start_ms: i64,
    end_ms: i64,
    is_final: bool,
}

#[derive(Default)]
struct InferenceQueue {
    finals: Vec<InferenceJob>,
    latest_partial_mic: Option<InferenceJob>,
    latest_partial_remote: Option<InferenceJob>,
    dropped_partial: bool,
    closed: bool,
}

struct SourceVadState {
    source: SourceKind,
    speaker: String,
    preroll: VecDeque<f32>,
    utterance: Vec<f32>,
    speaking: bool,
    utterance_start_ms: i64,
    silence_samples: usize,
    samples_since_partial: usize,
}

impl SourceVadState {
    fn new(source: SourceKind, speaker: String) -> Self {
        Self {
            source,
            speaker,
            preroll: VecDeque::with_capacity(PREROLL_SAMPLES + 2048),
            utterance: Vec::new(),
            speaking: false,
            utterance_start_ms: 0,
            silence_samples: 0,
            samples_since_partial: 0,
        }
    }

    fn reset(&mut self) {
        self.utterance.clear();
        self.preroll.clear();
        self.speaking = false;
        self.silence_samples = 0;
        self.samples_since_partial = 0;
    }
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
    let _ = params.app.emit("falling-behind", false);

    let queue = Arc::new((Mutex::new(InferenceQueue::default()), Condvar::new()));
    let infer_handle = spawn_inference_thread(
        params.app.clone(),
        Arc::clone(&params.ctx),
        params.session_id,
        params.has_remote,
        params.language.clone(),
        Arc::clone(&queue),
    );

    let mut mic_vad = SourceVadState::new(SourceKind::Mic, "Me".to_string());
    let mut remote_vad = SourceVadState::new(SourceKind::Remote, "Remote".to_string());

    let mut last_level_emit = Instant::now();
    let mut last_remote_speech: Option<Instant> = None;
    let mut was_paused = false;
    let pause_silence_samples = (TARGET_SAMPLE_RATE as usize) * PAUSE_SILENCE_MS / 1000;

    loop {
        if params.stop_flag.load(Ordering::Relaxed) {
            break;
        }

        let is_paused = params.pause_flag.load(Ordering::Relaxed);
        if is_paused && !was_paused {
            was_paused = true;
            let now_ms = params.session_started.elapsed().as_millis() as i64;
            flush_vad_to_final(&mut mic_vad, now_ms, &queue);
            flush_vad_to_final(&mut remote_vad, now_ms, &queue);
            let _ = params.app.emit("audio-level", 0.0_f32);
        } else if !is_paused && was_paused {
            was_paused = false;
        }

        match params.rx.recv_timeout(Duration::from_millis(60)) {
            Ok(chunk) => {
                if chunk.samples.is_empty() || is_paused {
                    continue;
                }

                let rms = compute_rms(&chunk.samples);

                if chunk.source == SourceKind::Mic {
                    if last_level_emit.elapsed() >= LEVEL_EMIT_INTERVAL {
                        let meter = (rms * 10.0).clamp(0.0, 1.0);
                        let _ = params.app.emit("audio-level", meter);
                        last_level_emit = Instant::now();
                    }
                } else if rms >= REMOTE_SPEECH_RMS_THRESHOLD {
                    last_remote_speech = Some(Instant::now());
                }

                let remote_active_now = params.has_remote
                    && last_remote_speech
                        .map(|t| t.elapsed() <= Duration::from_millis(REMOTE_SPEECH_HOLD_MS))
                        .unwrap_or(false);

                let vad_threshold = match chunk.source {
                    SourceKind::Mic if remote_active_now => MIC_VAD_RMS_THRESHOLD_DURING_REMOTE,
                    SourceKind::Mic => MIC_VAD_RMS_THRESHOLD,
                    SourceKind::Remote => REMOTE_SPEECH_RMS_THRESHOLD,
                };

                let vad = match chunk.source {
                    SourceKind::Mic => &mut mic_vad,
                    SourceKind::Remote => &mut remote_vad,
                };
                vad.speaker = chunk.speaker;

                process_vad_chunk(
                    vad,
                    &chunk.samples,
                    rms >= vad_threshold,
                    pause_silence_samples,
                    &params.session_started,
                    &queue,
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    for source in &mut params.sources {
        let _ = source.stop();
    }
    while let Ok(chunk) = params.rx.try_recv() {
        let vad = match chunk.source {
            SourceKind::Mic => &mut mic_vad,
            SourceKind::Remote => &mut remote_vad,
        };
        if vad.speaking {
            vad.utterance.extend_from_slice(&chunk.samples);
        }
    }

    let end_ms = params.session_started.elapsed().as_millis() as i64;
    flush_vad_to_final(&mut mic_vad, end_ms, &queue);
    flush_vad_to_final(&mut remote_vad, end_ms, &queue);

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
}

fn process_vad_chunk(
    vad: &mut SourceVadState,
    samples: &[f32],
    is_speech: bool,
    pause_silence_samples: usize,
    session_started: &Instant,
    queue: &Arc<(Mutex<InferenceQueue>, Condvar)>,
) {
    if !vad.speaking {
        push_preroll(&mut vad.preroll, samples);
        if is_speech {
            vad.speaking = true;
            vad.silence_samples = 0;
            vad.samples_since_partial = 0;
            let now_ms = session_started.elapsed().as_millis() as i64;
            let preroll_ms = (vad.preroll.len() as i64 * 1000) / (TARGET_SAMPLE_RATE as i64);
            vad.utterance_start_ms = (now_ms - preroll_ms).max(0);
            vad.utterance.clear();
            vad.utterance.extend(vad.preroll.iter().copied());
            vad.preroll.clear();
        }
        return;
    }

    vad.utterance.extend_from_slice(samples);
    vad.samples_since_partial += samples.len();

    if is_speech {
        vad.silence_samples = 0;
    } else {
        vad.silence_samples += samples.len();
    }

    let reached_pause = vad.silence_samples >= pause_silence_samples;
    let reached_cap = vad.utterance.len() >= MAX_UTTERANCE_SAMPLES;

    if reached_pause || reached_cap {
        let end_ms = session_started.elapsed().as_millis() as i64;
        let keep_len = if reached_pause {
            let trim_tail = vad
                .silence_samples
                .saturating_sub(TARGET_SAMPLE_RATE as usize / 5);
            vad.utterance.len().saturating_sub(trim_tail)
        } else {
            vad.utterance.len()
        };

        if keep_len >= MIN_INFER_SAMPLES {
            enqueue_job(
                queue,
                InferenceJob {
                    source: vad.source,
                    speaker: vad.speaker.clone(),
                    audio: vad.utterance[..keep_len].to_vec(),
                    start_ms: vad.utterance_start_ms,
                    end_ms: end_ms.max(vad.utterance_start_ms + 100),
                    is_final: true,
                },
            );
        }

        vad.reset();
    } else if vad.utterance.len() >= MIN_INFER_SAMPLES
        && vad.samples_since_partial >= PARTIAL_STEP_SAMPLES
    {
        vad.samples_since_partial = 0;
        let end_ms = session_started.elapsed().as_millis() as i64;
        enqueue_job(
            queue,
            InferenceJob {
                source: vad.source,
                speaker: vad.speaker.clone(),
                audio: vad.utterance.clone(),
                start_ms: vad.utterance_start_ms,
                end_ms: end_ms.max(vad.utterance_start_ms + 100),
                is_final: false,
            },
        );
    }
}

fn flush_vad_to_final(
    vad: &mut SourceVadState,
    end_ms: i64,
    queue: &Arc<(Mutex<InferenceQueue>, Condvar)>,
) {
    if vad.speaking && vad.utterance.len() >= MIN_INFER_SAMPLES {
        enqueue_job(
            queue,
            InferenceJob {
                source: vad.source,
                speaker: vad.speaker.clone(),
                audio: vad.utterance.clone(),
                start_ms: vad.utterance_start_ms,
                end_ms: end_ms.max(vad.utterance_start_ms + 100),
                is_final: true,
            },
        );
    }
    vad.reset();
}

fn enqueue_job(queue: &Arc<(Mutex<InferenceQueue>, Condvar)>, job: InferenceJob) {
    let (lock, cvar) = &**queue;
    let mut guard = lock.lock().expect("inference queue lock");
    if job.is_final {
        match job.source {
            SourceKind::Mic => guard.latest_partial_mic = None,
            SourceKind::Remote => guard.latest_partial_remote = None,
        }
        guard.finals.push(job);
        // Keep queued final jobs ordered by start timestamp so streams interleave cleanly.
        guard.finals.sort_by_key(|j| j.start_ms);
    } else {
        let was_some = match job.source {
            SourceKind::Mic => guard.latest_partial_mic.is_some(),
            SourceKind::Remote => guard.latest_partial_remote.is_some(),
        };
        if was_some {
            guard.dropped_partial = true;
        }
        match job.source {
            SourceKind::Mic => guard.latest_partial_mic = Some(job),
            SourceKind::Remote => guard.latest_partial_remote = Some(job),
        }
    }
    cvar.notify_one();
}

fn spawn_inference_thread(
    app: AppHandle,
    ctx: Arc<WhisperContext>,
    session_id: i64,
    has_remote: bool,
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
            let mut recent_remote: VecDeque<TranscriptSegment> =
                VecDeque::with_capacity(RECENT_REMOTE_HISTORY + 1);

            loop {
                let (job, dropped_before) = {
                    let (lock, cvar) = &*queue;
                    let mut guard = lock.lock().expect("inference queue lock");
                    while guard.finals.is_empty()
                        && guard.latest_partial_mic.is_none()
                        && guard.latest_partial_remote.is_none()
                        && !guard.closed
                    {
                        guard = cvar.wait(guard).expect("inference queue wait");
                    }

                    let dropped = guard.dropped_partial;
                    guard.dropped_partial = false;

                    if !guard.finals.is_empty() {
                        (guard.finals.remove(0), dropped)
                    } else if let Some(remote_partial) = guard.latest_partial_remote.take() {
                        (remote_partial, dropped)
                    } else if let Some(mic_partial) = guard.latest_partial_mic.take() {
                        (mic_partial, dropped)
                    } else {
                        break; // closed and empty
                    }
                };

                let infer_start = Instant::now();
                let seg_opt = infer_segment(
                    &mut state,
                    &job.speaker,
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
                        if job.source == SourceKind::Remote {
                            if recent_remote.len() >= RECENT_REMOTE_HISTORY {
                                recent_remote.pop_front();
                            }
                            recent_remote.push_back(seg.clone());
                            save_and_emit_final(&app, session_id, seg);
                        } else if has_remote && is_mic_bleed(&seg, &recent_remote) {
                            // Drop mic copy that duplicates overlapping remote speech.
                            continue;
                        } else {
                            save_and_emit_final(&app, session_id, seg);
                        }
                    } else {
                        let _ = app.emit("transcript-partial", seg);
                    }
                }
            }
        })
        .map_err(|e| format!("Failed to spawn Whisper inference thread: {e}"))
}

pub fn is_mic_bleed(mic: &TranscriptSegment, recent_remote: &VecDeque<TranscriptSegment>) -> bool {
    for remote in recent_remote {
        let overlap_start = remote.start_ms - BLEED_TIME_OVERLAP_TOLERANCE_MS;
        let overlap_end = remote.end_ms + BLEED_TIME_OVERLAP_TOLERANCE_MS;
        let overlaps = mic.end_ms >= overlap_start && mic.start_ms <= overlap_end;
        if overlaps && text_similarity(&mic.text, &remote.text) >= BLEED_SIMILARITY_THRESHOLD {
            return true;
        }
    }
    false
}

pub fn text_similarity(a: &str, b: &str) -> f32 {
    let norm_a = normalize_tokens(a);
    let norm_b = normalize_tokens(b);
    if norm_a.is_empty() || norm_b.is_empty() {
        return 0.0;
    }

    let set_a: HashSet<&str> = norm_a.iter().map(String::as_str).collect();
    let set_b: HashSet<&str> = norm_b.iter().map(String::as_str).collect();
    let intersection = set_a.intersection(&set_b).count() as f32;
    let union = set_a.union(&set_b).count() as f32;
    let jaccard = if union > 0.0 { intersection / union } else { 0.0 };

    let joined_a = norm_a.join(" ");
    let joined_b = norm_b.join(" ");
    let max_chars = joined_a.chars().count().max(joined_b.chars().count()) as f32;
    let edit_sim = if max_chars > 0.0 {
        1.0 - (levenshtein(&joined_a, &joined_b) as f32 / max_chars)
    } else {
        0.0
    };

    jaccard.max(edit_sim)
}

fn normalize_tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0; b_chars.len() + 1];

    for (i, ca) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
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
    speaker: &str,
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
        speaker: speaker.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_overlapping_mic_bleed() {
        let mut recent = VecDeque::new();
        recent.push_back(TranscriptSegment {
            speaker: "Remote".into(),
            language: Some("en".into()),
            text: "We should ship the Phase 2 build on Friday.".into(),
            start_ms: 4_000,
            end_ms: 7_000,
        });

        let bleed_mic = TranscriptSegment {
            speaker: "Me".into(),
            language: Some("en".into()),
            text: "We should ship the phase 2 build on Friday".into(),
            start_ms: 4_300,
            end_ms: 7_200,
        };
        assert!(is_mic_bleed(&bleed_mic, &recent));

        let distinct_mic = TranscriptSegment {
            speaker: "Me".into(),
            language: Some("en".into()),
            text: "Sounds good, I will test it tonight.".into(),
            start_ms: 4_500,
            end_ms: 6_800,
        };
        assert!(!is_mic_bleed(&distinct_mic, &recent));
    }
}
