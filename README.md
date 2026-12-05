# Vinxa Live

A macOS desktop application built with **Tauri v2**, **Rust**, and **React/TypeScript** for local, private live speech transcription using **whisper.cpp** (`whisper-rs`) and encrypted **SQLCipher** storage. Everything runs on-device—no cloud APIs and no telemetry.

---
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


## Prerequisites (Fresh Mac Setup)

Install the required toolchains before building:

1. **Xcode Command Line Tools** (provides `clang`, C/C++ headers, and macOS SDKs):
   ```bash
   xcode-select --install
   ```
2. **Homebrew** (if not installed):
   ```bash
   /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
   ```
3. **Node.js (LTS)** & **CMake** (CMake is required by `whisper-rs` to compile `whisper.cpp`):
   ```bash
   brew install node cmake
   ```
4. **Perl** (required by `openssl-src` when compiling vendored OpenSSL for SQLCipher; macOS ships `/usr/bin/perl`):
   ```bash
   perl -v || brew install perl
   ```
5. **Rust (`rustup`)**:
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
   Restart your terminal and verify:
   ```bash
   rustc --version && cargo --version
   ```

---

## Getting Started & Run Commands

1. **Clone the repository and install JS dependencies:**
   ```bash
   git clone https://github.com/Niyaz05/vinxa-live-macapp.git
   cd vinxa-live-macapp
   npm install
   ```

2. **Point Vinxa Live at your local Whisper `large-v3-turbo` model:**
   No model is downloaded by the app. At startup, Vinxa Live searches in this order:
   1. `VINXA_WHISPER_MODEL_PATH` environment variable
   2. Saved path in app settings (set via **"Choose model file..."** in the UI)
   3. Common local directories (`~/Library/Application Support/*/models`, `~/.cache/whisper*`, `~/.cache/huggingface/hub`, `~/models`, `~/projects/**/models`, Homebrew `whisper-cpp`, and `whisper.cpp/models`)

   On this Mac, the verified local GGML model lives at `/Users/shaikniyaz/models/ggml-large-v3-turbo.bin` (~1.5 GB, `ggml` format), which auto-discovery picks up automatically. To override it explicitly in a shell:
   ```bash
   export VINXA_WHISPER_MODEL_PATH="/Users/shaikniyaz/models/ggml-large-v3-turbo.bin"
   ```
   Or launch the app and click **"Choose model file..."** in **Live** or **Settings** to pick any `whisper.cpp` `.bin` (or supported `.gguf`) model via the native macOS file dialog.

3. **Run in development mode:**
   ```bash
   npm run tauri dev
   ```
   > **Note on first build speed:** The first `cargo` build takes several minutes because it compiles vendored OpenSSL (for SQLCipher), `whisper.cpp` (with Metal on Apple Silicon), and Tauri's Rust crates. Subsequent builds are incremental and fast.

4. **Frontend build & typecheck:**
   ```bash
   npm run build
   npx tsc --noEmit
   ```

5. **Production macOS bundle build:**
   ```bash
   npm run tauri build
   ```

6. **Rust checks, tests, formatting, and linting (run from `src-tauri/`):**
   ```bash
   cd src-tauri
   cargo check
   cargo test
   cargo fmt --check
   cargo clippy
   ```

---

## First-Run Checklist

1. Launch `npm run tauri dev` and wait for Vite + Cargo to finish compiling.
2. **Wait for "Model ready":** The `large-v3-turbo` model (~1.5 GB) loads and runs a short warm-up inference on a background thread at startup. The top-right status chip shows **Loading model...** while loading and switches to **Model ready** without freezing the UI.
3. **Grant Microphone Permission:** When you click **Start** for the first time, macOS prompts for microphone access.
   - During `npm run tauri dev`, macOS grants permission to the **Terminal app or IDE** (e.g., Terminal, iTerm2, VS Code) that launched the dev server.
   - In a packaged `.app` (`npm run tauri build`), macOS grants permission directly to **Vinxa Live** (`NSMicrophoneUsageDescription` in `src-tauri/Info.plist`).
4. **What you should see:**
   - The **Vinxa Live** main window (`960x680`) opens automatically with a left sidebar (**Live**, **Library**, **Settings**).
   - Clicking **Start** changes the chip to **Listening**, animates the **Mic** level meter as you speak, streams dimmer italic partial text (`transcript-partial`), and commits finalized segments (`transcript-segment`) with timestamps and auto-detected language badges when you pause.
   - Clicking **Stop** finishes and saves the encrypted session so it appears in **Library** and is searchable via FTS5.
5. **Open the Floating Overlay:** Press **`⌥⌘R`** (`Option + Command + R`) from anywhere to toggle the transparent always-on-top **Live Transcript** overlay window.

---

## Architecture Overview

```text
AudioSource (MicSource via cpal, or SystemAudioSource stub)
   │  16 kHz mono f32 PCM chunks
   ▼
VAD Collector Thread (RMS gate + 300 ms pre-roll + latest-wins partial slot)
   ├── emits `audio-level` ──────────────────────────────► Main UI meter
   ▼
Whisper Inference Thread (background, large-v3-turbo + Metal on Apple Silicon)
   ├── emits `transcript-partial` & `falling-behind` ────► useTranscript() (Main + Overlay)
   └── on pause ─► SqliteStorage (SQLCipher + Keychain) ─► emits `transcript-segment`
```

- **Shared Data Contract (`src-tauri/src/models.rs`)**: `TranscriptSegment` (`speaker`, `language`, `text`, `start_ms`, `end_ms`), `Session`, and `AudioChunk`.
- **Audio Capture (`src-tauri/src/audio/`)**: `AudioSource` trait (`mod.rs`), `cpal`-based `MicSource` (`mic.rs`) with downmixing + resampling (`resample.rs`), and `SystemAudioSource` stub (`system.rs`).
- **Whisper Pipeline (`src-tauri/src/whisper/`)**: Model discovery, format verification, background warm-up loader (`mod.rs`), and collector/inference worker threads (`worker.rs`) using the transcribe task (`set_translate(false)`) with multilingual auto-detect (`set_language(None)`).
- **Encrypted Storage (`src-tauri/src/storage/`)**: `SqliteStorage` using `rusqlite` `0.32` + `bundled-sqlcipher-vendored-openssl`, FTS5 trigram search (`search.rs`), versioned migrations (`schema.rs`), and a random 32-byte key stored in macOS Keychain (`keychain.rs`).

### Tauri Commands & Events

**Commands (`src-tauri/src/commands.rs`):**
- `start_transcription(device_name?, remote_device_name?, remote_label?, language?)` — waits if model is still loading, opens mic (+ optional Remote loopback stream), creates DB session, spawns worker.
- `pause_transcription()` / `resume_transcription()` — pauses/resumes capture without closing the session (drops incoming audio while paused and freezes the elapsed timer).
- `stop_transcription()` — drains trailing audio, joins worker threads, finishes DB session duration.
- `get_transcription_state()` / `set_capture_preferences(...)` — reads unified state machine (`idle` / `loading` / `listening` / `paused` / `stopping`) and syncs device/language settings for global hotkeys.
- `hide_overlay()` — hides the floating overlay window without destroying it.
- `relabel_segment(session_id, start_ms, end_ms, text, new_speaker)` — toggles a segment's speaker label (`Me` / `Remote`) in SQLCipher + FTS5 and syncs UI views.
- `list_audio_devices()` — enumerates macOS audio input devices.
- `get_model_status()` / `set_model_path(path)` — resolves, validates, and background-loads the local `large-v3-turbo` model.
- `get_shortcut_statuses()` / `update_shortcut(id, shortcut)` / `reset_shortcuts()` — manages global hotkeys (`⌥⌘R`, `⌥⌘S`, `⌥⌘P`, `⌥⌘X`).
- `start_mock_capture()` — fallback demo command emitting 5 alternating mock segments.
- `list_sessions()`, `load_segments(session_id)`, `search_transcripts(query)`, `delete_session(session_id)` — encrypted session library operations.

**Events:**
- `transcription-state` (`{ state, session_id, elapsed_ms, has_remote, message }`)
- `transcript-partial` (`TranscriptSegment`)
- `transcript-segment` (`TranscriptSegment`)
- `segment-relabeled` (`{ session_id, start_ms, end_ms, text, speaker }`)
- `audio-level` (`number` `0.0..1.0`)
- `falling-behind` (`boolean`)
- `model-status` (`ModelStatus`)
- `mock-capture-finished` (`()`)

---

## Capturing Both Sides of a Call

By default, Vinxa Live captures only your **Microphone** and tags those segments as **Me**. If your laptop speakers play meeting audio aloud, the microphone will re-capture that audio and label it **Me** as well.

1. **Use Headphones (Quickest):** Wearing headphones prevents speaker output from leaking into your microphone while you use Vinxa Live for your own voice, or while clicking any segment's speaker badge to relabel it manually.
2. **Capture Remote Audio Today with BlackHole 2ch (Stopgap):**
   - Install BlackHole 2ch:
     ```bash
     brew install blackhole-2ch
     ```
   - Open macOS **Audio MIDI Setup** (`Applications → Utilities → Audio MIDI Setup`).
   - Click **`+` → Create Multi-Output Device**, and check both your **headphones/speakers** (so you can still hear the call) and **BlackHole 2ch**.
   - In **System Settings → Sound → Output** (or your meeting app's speaker setting), select the **Multi-Output Device**.
   - In Vinxa Live **Settings → Audio Sources**, set **Remote source** to **BlackHole 2ch**.
   - Remote audio is now captured as its own stream and tagged **Remote** (configurable), serialized through the same Whisper model with mic-bleed suppression enabled.
3. **Upcoming ScreenCaptureKit Support:** ScreenCaptureKit system-audio capture (owned by a teammate, plugging into `SystemAudioSource` in `src-tauri/src/audio/system.rs`) will capture meeting app audio directly and replace the BlackHole setup step.

---

## Future Work

- **Participant Consent (`CONSENT`):** When using Vinxa Live, you know you are recording, but the other people in the meeting should also be notified and give consent that they are being recorded (for example via pre-call consent prompts, automated meeting disclosures, or consent tracking).
- **Cloud Persistence Storage:** Optional encrypted cloud storage and sync for recorded audio/transcript sessions in addition to the local SQLCipher database.

---

## Phase 1: UI & Mock Pipeline (Updated)

- **Floating Transcript Overlay (`src/components/Overlay.tsx`)**: Transparent, always-on-top, frameless second Tauri window (`label: "overlay"`) toggled globally via **`⌥⌘R`**, sharing the `useTranscript` hook (`src/hooks/useTranscript.ts`) so both partials and finalized segments appear in sync.
- **Main Dashboard (`src/App.tsx`)**: Routed by window label in `src/main.tsx`, providing **Live**, **Library**, and **Settings** views, plus a **Mock Demo** button in the Live toolbar for testing UI streaming without a microphone or model.

---

## What Is Mocked / Not Done Yet

- **System Audio Capture (ScreenCaptureKit)**: Owned by a teammate. `src-tauri/src/audio/system.rs` contains a `SystemAudioSource` stub implementing `AudioSource` with a `TODO(teammate)` marker where ScreenCaptureKit 16 kHz mono f32 chunks will plug into the pipeline.
- **Mock Fallback**: `start_mock_capture` (the **Mock Demo** button in Live view) remains available to exercise the UI event flow without microphone input.

---

## Troubleshooting

- **Blank or missing window on `npm run tauri dev`:**
  - Verify `src-tauri/tauri.conf.json` has `"visible": true` on `"main"`, `build.devUrl` matches `vite.config.ts` (`http://localhost:1420`), and both `"main"` and `"overlay"` are listed in `src-tauri/capabilities/default.json`.
  - Open WebView DevTools (`Cmd + Option + I`) to check for console errors.
- **Port `1420` already in use:**
  - Stop any leftover Vite process: `lsof -ti :1420 | xargs kill`
- **Model not found or wrong format:**
  - Click **"Choose model file..."** in **Live** or **Settings**, or export `VINXA_WHISPER_MODEL_PATH="/path/to/ggml-large-v3-turbo.bin"`.
  - `whisper-rs` (`whisper.cpp`) requires a `ggml` `.bin` file (magic `0x67676d6c`). Hugging Face `.safetensors`, MLX, and CTranslate2/faster-whisper models cannot be loaded directly without converting to `ggml`.
- **Microphone permission denied:**
  - Open **System Settings → Privacy & Security → Microphone** and enable access for your Terminal/IDE (when running `npm run tauri dev`) or **Vinxa Live** (when running a built bundle), then restart the app.
- **Slow first Rust build / SQLCipher / OpenSSL errors:**
  - Ensure `xcode-select --install`, `cmake`, and `perl` are installed. First-time compilation of `openssl-src` and `whisper-rs-sys` takes several minutes.
- **Transcript lagging ("Falling behind real time"):**
  - Ensure no heavy GPU/CPU tasks are competing with Metal, or set a specific **Language** in **Settings** instead of auto-detect. Vinxa Live automatically merges partial windows rather than queuing stale audio.
- **Resetting local app data & encryption key:**
  - Delete the app data directory: `rm -rf "$HOME/Library/Application Support/com.shaikniyaz.vinxa-live"`
  - If needed, remove the Keychain item `com.shaikniyaz.vinxa-live` (`sqlcipher-db-key`) in **Keychain Access**.
