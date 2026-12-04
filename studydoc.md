# Vinxa Live — Architecture & Study Documentation

This document explains the three core components of **Vinxa Live** (macOS Tauri v2 + Rust + React/TypeScript):
1. **ScreenCaptureKit** (System Audio Capture & `AudioSource` Integration)
2. **Tauri v2 & Whisper** (`whisper-rs` / `whisper.cpp` Streaming Pipeline & Multi-Window UI)
3. **Database (SQLite / SQLCipher / FTS5)** (Encrypted Local Storage & macOS Keychain)

---

## 1. ScreenCaptureKit (System Audio Capture)

### Purpose
Capture meeting/application audio output on macOS (e.g., Zoom, Microsoft Teams, Google Meet in a browser) without requiring third-party virtual audio loopback drivers (such as BlackHole), and deliver normalized PCM audio into the same transcription pipeline used by the microphone.

### Current Status & Integration Point in This Repo
- **Owned by teammate** (not implemented yet in this branch).
- Plugs directly into the Rust audio abstraction defined in `src-tauri/src/audio/mod.rs`:
  - **`TARGET_SAMPLE_RATE = 16_000`** (16 kHz mono `f32` PCM).
  - **`AudioSource` trait**:
    ```rust
    pub trait AudioSource: Send {
        fn name(&self) -> &str;
        fn start(&mut self, tx: SyncSender<Vec<f32>>) -> Result<(), String>;
        fn stop(&mut self) -> Result<(), String>;
    }
    ```
  - **Stub file**: `src-tauri/src/audio/system.rs` defines `SystemAudioSource` (`name() -> "Remote"`) with a `TODO(teammate)` marker.
  - **Shared audio buffer contract**: `src-tauri/src/models.rs` preserves `AudioChunk`:
    ```rust
    pub struct AudioChunk {
        pub system_audio: Vec<f32>, // 16 kHz mono
        pub mic_audio: Vec<f32>,    // 16 kHz mono
        pub timestamp_ms: u64,
    }
    ```
  - **Resampler & downmixer**: `src-tauri/src/audio/resample.rs` (`MonoResampler`) converts arbitrary multi-channel device sample rates (commonly 44.1 kHz or 48 kHz stereo) into 16 kHz mono `f32` using channel averaging and linear interpolation across chunk boundaries.

### How ScreenCaptureKit Fits End-to-End
1. **Discovery (`SCShareableContent`)**: Enumerate running applications and displays on macOS, filtering to allowed meeting apps or system audio while excluding Vinxa Live itself (and optionally excluding non-meeting apps).
2. **Stream Configuration (`SCStreamConfiguration`)**:
   - Enable `capturesAudio = true`, `excludesCurrentProcessAudio = true`.
   - Set desired sample rate / channel count (or accept native 48 kHz stereo `Float32` `CMSampleBuffer`s and pass them through `MonoResampler`).
3. **Stream Output (`SCStreamOutput`)**:
   - Extract `AudioBufferList` samples from incoming `CMSampleBuffer`s.
   - Downmix + resample to 16 kHz mono `f32`.
   - Push chunks with `tx.try_send(...)` into a bounded `SyncSender<Vec<f32>>` (matching `MicSource` in `src-tauri/src/audio/mic.rs`).
4. **Dual-Stream Transcription / Labeling**:
   - `MicSource` produces `"Me"` segments.
   - `SystemAudioSource` produces `"Remote"` segments (or speaker-diarized labels if paired with a diarizer).

### Notes & Gotchas for ScreenCaptureKit
- **macOS Screen Recording Permission (TCC)**: ScreenCaptureKit audio capture requires Screen & System Audio Recording permission (`NSScreenCaptureUsageDescription` / Screen Recording entitlement). During `npm run tauri dev`, macOS attributes this permission to the **Terminal or IDE** launching the dev server; in production (`npm run tauri build`), it is granted to the signed `.app` bundle.
- **Never Block the Audio Callback**: CoreAudio / ScreenCaptureKit output delegates run on real-time priority threads. Always use non-blocking `try_send` on a bounded channel; never lock the database or run Whisper inference inside the audio callback.
- **Acoustic Echo / Mic Bleed**: If the user uses laptop speakers instead of headphones, remote audio from ScreenCaptureKit will bleed into `MicSource`. Downstream echo cancellation (e.g., AEC / VQE using the remote track as reference) or speaker energy comparison is needed before running mic ASR in speakerphone setups.
- **Clock Alignment**: `cpal` (`MicSource`) and `SCStream` (`SystemAudioSource`) run on independent hardware/virtual clocks; tag chunks with monotonic timestamps relative to session start (`Instant::now()`) rather than trusting raw buffer counts over long calls.

---

## 2. Tauri v2 & Whisper (`whisper-rs` / `whisper.cpp`)

### Purpose
Provide a responsive native macOS desktop shell (main dashboard + global floating overlay) backed by local, zero-network, Metal-accelerated Whisper transcription.

### Tauri v2 Architecture in Vinxa Live
- **Multi-Window Setup (`src-tauri/tauri.conf.json`)**:
  - `"main"` window: `960x680` (`minWidth: 720`, `minHeight: 520`), `visible: true`, `focus: true`.
  - `"overlay"` window: `500x300`, `transparent: true`, `alwaysOnTop: true`, `decorations: false`, `skipTaskbar: true`, `visible: false`, `resizable: true`.
- **Window Routing (`src/main.tsx`)**:
  - Reads `getCurrentWebviewWindow().label` (wrapped in a safe fallback + React `ErrorBoundary` so errors never produce a silent blank screen).
  - Renders `<Overlay />` when label is `"overlay"`, otherwise `<App />`.
- **Capabilities & Permissions (`src-tauri/capabilities/default.json`)**:
  - Tauri v2 enforces an explicit ACL per window label. **Both `"main"` and `"overlay"` must be listed** in `"windows"`.
  - Permissions granted: `core:default`, `core:event:default`, `core:window:default`, `opener:default`, `dialog:allow-open`, `global-shortcut:allow-register`, `global-shortcut:allow-unregister`.
- **Global Shortcut (`src-tauri/src/lib.rs`)**:
  - Registers `⌥⌘R` (`Modifiers::ALT | Modifiers::SUPER` + `Code::KeyR`) via `tauri-plugin-global-shortcut`.
  - Checks `event.state() == ShortcutState::Pressed` (prevents double-toggle on key release) and toggles `"overlay"` visibility (`show()`/`set_focus()` vs `hide()`).
  - Logs a warning if registration fails instead of aborting `.setup()` with `?`, so a shortcut collision never prevents the main window from opening.
- **Typed Frontend Event Layer (`src/hooks/useTranscript.ts` & `src/types/transcript.ts`)**:
  - Single shared hook used by both `App` (`LiveView`) and `Overlay`.
  - Subscribes to `transcript-partial`, `transcript-segment`, `audio-level`, `falling-behind`, `model-status`, `transcription-status`, and `mock-capture-finished`.
- **Commands (`src-tauri/src/commands.rs`)**:
  - `start_transcription(device_name?, language?)`
  - `stop_transcription()`
  - `list_audio_devices()`
  - `get_model_status()`
  - `set_model_path(path)`
  - `start_mock_capture()` (fallback demo mode)
  - `list_sessions()`, `load_segments(session_id)`, `search_transcripts(query)`, `delete_session(session_id)`

### Whisper Pipeline (`src-tauri/src/whisper/`)
1. **Model Discovery & Verification (`mod.rs`)**:
   - Resolution order:
     1. `VINXA_WHISPER_MODEL_PATH` environment variable
     2. Saved path in `app_data_dir()/settings.json` (updated via `set_model_path` and native `@tauri-apps/plugin-dialog` picker)
     3. Auto-search across `~/Library/Application Support/*/models`, `~/.cache/whisper*`, `~/.cache/huggingface/hub`, `~/models`, `~/projects/**/models`, Homebrew `whisper-cpp`, and `whisper.cpp/models` for `*large-v3-turbo*` (`.bin` / `.gguf`).
   - Validates file size and magic header (`lmgg` = `0x67676d6c` GGML format, or `GGUF`), rejecting broken symlinks and unsupported formats (like `.safetensors`, MLX, or CTranslate2) with actionable UI messages.
2. **Background Model Loading & Warm-Up (`ModelManager` in `mod.rs`)**:
   - Loads `ggml-large-v3-turbo.bin` (~1.5 GB / `1623.92 MB`) once on a dedicated `"vinxa-model-loader"` thread at startup using `WhisperContextParameters` with `use_gpu(cfg!(all(target_os = "macos", target_arch = "aarch64")))`.
   - Runs a 0.5-second silent warm-up inference so Metal shader pipelines compile before the user speaks.
   - `ModelManager` uses `Mutex` + `Condvar` so clicking **Start** while loading waits cleanly on a blocking task without freezing the UI.
3. **Rolling-Window Streaming (`worker.rs`)**:
   - **Collector thread (`vinxa-vad-collector`)**:
     - Computes RMS energy on incoming 16 kHz mono chunks and emits throttled `audio-level` (`0.0..1.0`) every 80 ms.
     - Uses a `300 ms` pre-roll ring buffer and `VAD_RMS_THRESHOLD = 0.012` to skip silence without clipping first syllables.
     - Enqueues partial windows (`>= 800 ms`, stepped every `1.2 s`) into a **latest-wins 1-slot buffer** (`latest_partial`). If Whisper is still busy, the newer window overwrites the stale pending partial instead of queuing a backlog.
     - Enqueues a **final job** when `750 ms` of silence is detected or the utterance hits `15 s`.
   - **Inference thread (`vinxa-whisper-infer`)**:
     - Configures `FullParams::new(SamplingStrategy::Greedy { best_of: 1 })` with `set_translate(false)` (transcribe mode), `set_language(None)` for multilingual auto-detect (or explicit language code), `set_no_context(true)`, and `set_suppress_nst(true)`.
     - Monitors inference wall-clock time and dropped partials; emits `falling-behind` (`true`/`false`) when inference lags real time (> 1.8 s or overwritten partial).
     - Emits `transcript-partial` while speaking; on final jobs, saves `TranscriptSegment` to SQLCipher and emits `transcript-segment`.

### Notes & Gotchas for Tauri & Whisper
- **Apple Silicon vs Intel Builds**: `src-tauri/Cargo.toml` enables `whisper-rs` `features = ["metal"]` only under `[target.'cfg(all(target_os = "macos", target_arch = "aarch64"))'.dependencies]`, while keeping plain `whisper-rs = "0.16.0"` in `[dependencies]` so Intel Macs still compile cleanly.
- **Format Compatibility**: `whisper-rs` (`whisper.cpp`) requires `ggml` `.bin` models (`lmgg` magic). Hugging Face `.safetensors`, MLX, and faster-whisper/CTranslate2 directories cannot be loaded directly without conversion.
- **Microphone Permission in `tauri dev`**: Declared in `src-tauri/Info.plist` (`NSMicrophoneUsageDescription`), but during `npm run tauri dev` macOS checks permission for the **parent Terminal/IDE** rather than the unbundled debug binary.
- **Privacy**: Never log transcript text at `info` level; all Whisper inference runs locally with zero network requests.

---

## 3. Database (SQLite + SQLCipher + FTS5)

### Purpose
Persist recorded sessions and finalized transcript segments locally with transparent AES-256 encryption at rest (SQLCipher) and fast multilingual full-text search (SQLite FTS5 trigram index).

### Implementation in This Repo (`src-tauri/src/storage/`)
- **Dependencies (`src-tauri/Cargo.toml`)**:
  - `rusqlite = { version = "0.32", features = ["bundled-sqlcipher-vendored-openssl"] }`
  - `zeroize = "1"`
  - `keyring = { version = "3", features = ["apple-native"] }`
  - `getrandom = "0.3"`
- **Key Management (`keychain.rs`)**:
  - Generates a cryptographically random 32-byte key once using `getrandom::fill`, hex-encodes it into `Zeroizing<String>`, and stores it in the **macOS Keychain** under service `"com.shaikniyaz.vinxa-live"` / account `"sqlcipher-db-key"`.
  - Never hardcodes keys or writes keys to disk.
- **Encrypted Connection & File Hardening (`sqlite.rs`)**:
  - Database file lives at `app_data_dir()/vinxa-live.db`.
  - `SqliteStorage::open(path, key)` creates the parent directory if needed, sets `0o600` (owner read/write only) permissions, applies `PRAGMA key = "x'...'"` (zeroized immediately after use), verifies decryption with `SELECT count(*) FROM sqlite_master`, and enables:
    - `PRAGMA foreign_keys = ON`
    - `PRAGMA journal_mode = WAL`
    - `PRAGMA secure_delete = ON`
    - `PRAGMA temp_store = MEMORY`
- **Schema & Versioned Migrations (`schema.rs`)**:
  - Tracked via `PRAGMA user_version` (currently `1`). Rule: **never edit `V1`**; future changes must append `V2` and an `if version < 2` block.
  - Tables:
    - `sessions(id, title, started_at, duration_sec, summary)`
    - `segments(id, session_id -> sessions(id) ON DELETE CASCADE, speaker, language, text, start_ms, end_ms CHECK (end_ms >= start_ms))`
    - `idx_segments_session(session_id, start_ms)`
    - `transcript_fts` (`FTS5`, `tokenize='trigram'`, `content='segments'`, `secure-delete=1`) kept synchronized by `segments_ai`, `segments_ad`, and `segments_au` triggers.
- **Full-Text Search (`search.rs`)**:
  - **Queries >= 3 characters**: Uses FTS5 `MATCH` with double-quoted escaped query (`"..."` so user punctuation like `" OR (` or SQL injection strings are treated as literal text), grouped by `session_id` and ranked by `min(hits.score)` then `started_at DESC` (limit 50).
  - **Queries < 3 characters**: Falls back to `instr(lower(g.text), lower(?1)) > 0` because FTS5 trigram indexes require at least 3 characters per token.
- **Tauri State & Wiring (`commands.rs`, `lib.rs`)**:
  - `rusqlite::Connection` is `Send` but `!Sync`, so it is wrapped in `DbState(Mutex<Result<SqliteStorage, String>>)` via `app.manage(...)`.
  - Session lifecycle:
    1. `start_transcription` -> `save_session` creates a row and gets `session_id`.
    2. Whisper finalization -> `save_segment(session_id, &segment)` inserts each finalized utterance.
    3. `stop_transcription` -> `finish_session(session_id, duration_sec, None)` records final duration.
  - Library UI commands: `list_sessions`, `load_segments`, `search_transcripts`, `delete_session`.

### Notes & Gotchas for Database
- **Slow First Compile**: `bundled-sqlcipher-vendored-openssl` builds OpenSSL and SQLCipher from C sources on the first `cargo build`/`cargo test`, requiring Xcode Command Line Tools (`clang`) and `perl`. Subsequent builds are cached.
- **Keychain vs. Database Coupling**: If you delete the Keychain entry `com.shaikniyaz.vinxa-live` (`sqlcipher-db-key`) without deleting `vinxa-live.db`, a newly generated key cannot decrypt the existing database file. When resetting local data, remove both `~/Library/Application Support/com.shaikniyaz.vinxa-live` and the Keychain item.
- **Multilingual Search**: Verified in `src-tauri/tests/storage_tests.rs` across English (`"budget"`), Hindi/Devanagari (`"बैठक"`), Spanish (`"reunión"`), short 2-char substring (`"ok"`), empty/malformed FTS queries, wrong-key rejection, non-plaintext file header check, and cascade deletion.
