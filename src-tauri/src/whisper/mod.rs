//! Local Whisper model discovery, format verification, background loading, and worker.
pub mod worker;

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub const DEFAULT_MODEL_PATH: &str = "/Users/shaikniyaz/models/ggml-large-v3-turbo.bin";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelStatus {
    pub status: String, // "missing" | "loading" | "ready" | "error"
    pub available: bool,
    pub path: Option<String>,
    pub file_size_bytes: Option<u64>,
    pub format: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedAppSettings {
    pub model_path: Option<String>,
    pub shortcuts: Option<std::collections::HashMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelFormat {
    Ggml,
    Gguf,
    Unsupported(String),
}

impl ModelFormat {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Ggml => "ggml",
            Self::Gguf => "gguf",
            Self::Unsupported(s) => s.as_str(),
        }
    }

    pub fn is_loadable(&self) -> bool {
        matches!(self, Self::Ggml | Self::Gguf)
    }
}

struct ModelStateInner {
    status: String,
    path: Option<PathBuf>,
    file_size_bytes: Option<u64>,
    format: Option<String>,
    message: Option<String>,
    ctx: Option<Arc<WhisperContext>>,
    generation: u64,
}

pub struct ModelManager {
    inner: Mutex<ModelStateInner>,
    condvar: Condvar,
}

impl ModelManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(ModelStateInner {
                status: "missing".to_string(),
                path: None,
                file_size_bytes: None,
                format: None,
                message: None,
                ctx: None,
                generation: 0,
            }),
            condvar: Condvar::new(),
        }
    }

    pub fn current_status(&self) -> ModelStatus {
        let guard = self.inner.lock().expect("model manager lock");
        ModelStatus {
            status: guard.status.clone(),
            available: guard.path.is_some() && guard.status != "missing",
            path: guard.path.as_ref().map(|p| p.to_string_lossy().to_string()),
            file_size_bytes: guard.file_size_bytes,
            format: guard.format.clone(),
            message: guard.message.clone(),
        }
    }

    pub fn wait_for_context(&self) -> Result<Arc<WhisperContext>, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Model manager lock poisoned".to_string())?;
        while guard.status == "loading" {
            guard = self
                .condvar
                .wait(guard)
                .map_err(|_| "Model manager wait failed".to_string())?;
        }
        if let Some(ctx) = &guard.ctx {
            return Ok(Arc::clone(ctx));
        }
        Err(guard.message.clone().unwrap_or_else(|| {
            "Whisper large-v3-turbo model is not loaded. Choose a valid ggml/GGUF model file in Settings.".to_string()
        }))
    }
}

impl Default for ModelManager {
    fn default() -> Self {
        Self::new()
    }
}

fn settings_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("settings.json"))
}

pub fn load_app_settings(app: &AppHandle) -> SavedAppSettings {
    let Some(path) = settings_file_path(app) else {
        return SavedAppSettings::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return SavedAppSettings::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_app_settings(app: &AppHandle, settings: &SavedAppSettings) -> Result<(), String> {
    let path = settings_file_path(app)
        .ok_or_else(|| "Could not resolve app data directory for settings".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create settings directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to save settings: {e}"))
}

pub fn load_saved_model_path(app: &AppHandle) -> Option<PathBuf> {
    load_app_settings(app)
        .model_path
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

pub fn save_model_path_setting(app: &AppHandle, model_path: &Path) -> Result<(), String> {
    let mut current = load_app_settings(app);
    current.model_path = Some(model_path.to_string_lossy().to_string());
    save_app_settings(app, &current)
}

/// Inspects a candidate model file's size and magic header bytes.
pub fn inspect_model_file(path: &Path) -> Result<(u64, ModelFormat), String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Model file '{}' is not accessible: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", path.display()));
    }
    let size = meta.len();
    if size < 1_000_000 {
        return Err(format!(
            "Model file '{}' is too small ({size} bytes) to be a valid Whisper model",
            path.display()
        ));
    }

    let mut file = File::open(path)
        .map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
    let mut magic = [0u8; 16];
    let n = file
        .read(&mut magic)
        .map_err(|e| format!("Failed to read header of '{}': {e}", path.display()))?;
    if n < 4 {
        return Err(format!("Model file '{}' header is truncated", path.display()));
    }

    // whisper.cpp GGML magic: 0x67676d6c (little-endian "lmgg") or legacy ggmf/ggjt
    let fmt = if &magic[..4] == b"lmgg"
        || &magic[..4] == b"ggml"
        || &magic[..4] == b"fmgg"
        || &magic[..4] == b"tjgg"
    {
        ModelFormat::Ggml
    } else if &magic[..4] == b"GGUF" {
        ModelFormat::Gguf
    } else if magic[0] == b'{' || (n >= 8 && u64::from_le_bytes(magic[..8].try_into().unwrap_or([0; 8])) < 10_000_000 && path.extension().and_then(|e| e.to_str()) == Some("safetensors")) {
        ModelFormat::Unsupported("Hugging Face safetensors/config (convert to whisper.cpp ggml .bin)".to_string())
    } else {
        ModelFormat::Unsupported(format!(
            "Unrecognized binary header {:02x}{:02x}{:02x}{:02x} (whisper.cpp requires ggml .bin or GGUF)",
            magic[0], magic[1], magic[2], magic[3]
        ))
    };

    Ok((size, fmt))
}

fn collect_matching_models(dir: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    if max_depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                collect_matching_models(&p, max_depth - 1, out);
                continue;
            }
        }
        // Also follow symlinks via metadata for Hugging Face snapshot files
        if p.is_dir() {
            collect_matching_models(&p, max_depth - 1, out);
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        let ext_ok = lower.ends_with(".bin") || lower.ends_with(".gguf");
        if ext_ok && lower.contains("large-v3-turbo") && std::fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
            out.push(p);
        }
    }
}

/// Resolves the Whisper large-v3-turbo model path in priority order:
/// 1) `VINXA_WHISPER_MODEL_PATH` env var
/// 2) Saved app settings path
/// 3) Auto-search common local model directories
pub fn resolve_model_candidate(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("VINXA_WHISPER_MODEL_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }

    if let Some(saved) = load_saved_model_path(app) {
        if std::fs::metadata(&saved).map(|m| m.is_file()).unwrap_or(false) {
            return Some(saved);
        }
    }

    let mut search_roots: Vec<(PathBuf, usize)> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(&home);
        // ~/Library/Application Support/*/models
        let app_support = home_path.join("Library/Application Support");
        if let Ok(entries) = std::fs::read_dir(&app_support) {
            for entry in entries.flatten() {
                let models_dir = entry.path().join("models");
                if models_dir.is_dir() {
                    search_roots.push((models_dir, 2));
                }
            }
        }
        // ~/.cache/whisper* and ~/.cache/huggingface/hub
        let cache_dir = home_path.join(".cache");
        if let Ok(entries) = std::fs::read_dir(&cache_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("whisper") {
                    search_roots.push((entry.path(), 3));
                }
            }
        }
        search_roots.push((cache_dir.join("huggingface/hub"), 5));
        search_roots.push((home_path.join("models"), 2));
        search_roots.push((home_path.join("whisper.cpp/models"), 2));

        // ~/projects/**/models (bounded depth)
        let projects_dir = home_path.join("projects");
        if projects_dir.is_dir() {
            search_roots.push((projects_dir, 4));
        }
    }

    search_roots.push((PathBuf::from("/opt/homebrew/share/whisper-cpp"), 3));
    search_roots.push((PathBuf::from("/opt/homebrew/Cellar/whisper-cpp"), 4));
    search_roots.push((PathBuf::from("/usr/local/share/whisper-cpp"), 3));

    let mut candidates = Vec::new();
    for (root, depth) in search_roots {
        collect_matching_models(&root, depth, &mut candidates);
    }

    // Prefer valid GGML .bin files first, then GGUF, then anything else found.
    let mut gguf_fallback: Option<PathBuf> = None;
    let mut other_fallback: Option<PathBuf> = None;

    for candidate in candidates {
        match inspect_model_file(&candidate) {
            Ok((_, ModelFormat::Ggml)) => return Some(candidate),
            Ok((_, ModelFormat::Gguf)) => {
                if gguf_fallback.is_none() {
                    gguf_fallback = Some(candidate);
                }
            }
            _ => {
                if other_fallback.is_none() {
                    other_fallback = Some(candidate);
                }
            }
        }
    }

    gguf_fallback.or(other_fallback)
}

pub fn emit_model_status(app: &AppHandle, status: &ModelStatus) {
    let _ = app.emit("model-status", status);
}

/// Starts loading (and warming up) the Whisper model on a background thread.
pub fn start_background_load(app: AppHandle, manager: Arc<ModelManager>, path: PathBuf) {
    let generation = {
        let mut guard = manager.inner.lock().expect("model manager lock");
        if guard.path.as_deref() == Some(path.as_path())
            && (guard.status == "ready" || guard.status == "loading")
        {
            return;
        }
        guard.generation += 1;
        guard.status = "loading".to_string();
        guard.path = Some(path.clone());
        guard.file_size_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
        guard.format = inspect_model_file(&path)
            .ok()
            .map(|(_, f)| f.as_str().to_string());
        guard.message = Some("Loading Whisper model into memory...".to_string());
        guard.ctx = None;
        guard.generation
    };

    emit_model_status(&app, &manager.current_status());
    worker::emit_status(
        &app,
        "loading",
        Some("Loading large-v3-turbo model...".to_string()),
    );

    let _ = std::thread::Builder::new()
        .name("vinxa-model-loader".into())
        .spawn(move || {
            let result = load_and_warmup_model(&path);
            let mut guard = manager.inner.lock().expect("model manager lock");
            if guard.generation != generation {
                return;
            }

            match result {
                Ok((ctx, size, fmt)) => {
                    guard.status = "ready".to_string();
                    guard.file_size_bytes = Some(size);
                    guard.format = Some(fmt);
                    guard.message = None;
                    guard.ctx = Some(ctx);
                    let status = ModelStatus {
                        status: "ready".to_string(),
                        available: true,
                        path: Some(path.to_string_lossy().to_string()),
                        file_size_bytes: Some(size),
                        format: guard.format.clone(),
                        message: None,
                    };
                    drop(guard);
                    manager.condvar.notify_all();
                    emit_model_status(&app, &status);
                    worker::emit_status(&app, "idle", None);
                }
                Err(err) => {
                    guard.status = "error".to_string();
                    guard.ctx = None;
                    guard.message = Some(err.clone());
                    let status = ModelStatus {
                        status: "error".to_string(),
                        available: true,
                        path: Some(path.to_string_lossy().to_string()),
                        file_size_bytes: guard.file_size_bytes,
                        format: guard.format.clone(),
                        message: Some(err.clone()),
                    };
                    drop(guard);
                    manager.condvar.notify_all();
                    emit_model_status(&app, &status);
                    worker::emit_status(&app, "error", Some(err));
                }
            }
        });
}

fn load_and_warmup_model(path: &Path) -> Result<(Arc<WhisperContext>, u64, String), String> {
    let (size, fmt) = inspect_model_file(path)?;
    if !fmt.is_loadable() {
        return Err(format!(
            "Model file '{}' has unsupported format ({}). whisper-rs requires a whisper.cpp ggml .bin file.",
            path.display(),
            fmt.as_str()
        ));
    }

    let path_str = path
        .to_str()
        .ok_or_else(|| "Model path contains invalid UTF-8".to_string())?;
    let mut ctx_params = WhisperContextParameters::default();
    ctx_params.use_gpu(cfg!(all(target_os = "macos", target_arch = "aarch64")));

    let ctx = WhisperContext::new_with_params(path_str, ctx_params).map_err(|e| {
        format!(
            "Failed to load Whisper model '{}' (format: {}): {e}. If this is a GGUF file incompatible with whisper.cpp, select a ggml .bin model.",
            path.display(),
            fmt.as_str()
        )
    })?;

    // Short warm-up inference on 0.5s of silence so Metal shaders/buffers initialize up front.
    if let Ok(mut state) = ctx.create_state() {
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_translate(false);
        params.set_language(None);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_no_context(true);
        let silence = vec![0.0_f32; 8_000];
        let _ = state.full(params, &silence);
    }

    Ok((Arc::new(ctx), size, fmt.as_str().to_string()))
}
