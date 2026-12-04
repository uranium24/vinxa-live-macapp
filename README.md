# Vinxa Live

A macOS desktop application built with **Tauri v2**, **Rust**, and **React/TypeScript** for local, private live speech transcription using **whisper.cpp** (`whisper-rs`) and encrypted **SQLCipher** storage. Everything runs on-device—no cloud APIs and no telemetry.

---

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
- `start_transcription(device_name?, language?)` — waits if model is still loading, opens mic stream, creates DB session, spawns worker.
- `stop_transcription()` — drains trailing audio, joins worker threads, finishes DB session duration.
- `list_audio_devices()` — enumerates macOS microphone input devices.
- `get_model_status()` — returns `{ status, available, path, file_size_bytes, format, message }`.
- `set_model_path(path)` — validates model format, saves path in app settings, and triggers background load + warm-up.
- `start_mock_capture()` — fallback demo command emitting 5 alternating mock segments.
- `list_sessions()`, `load_segments(session_id)`, `search_transcripts(query)`, `delete_session(session_id)` — encrypted session library operations.

**Events:**
- `transcript-partial` (`TranscriptSegment`)
- `transcript-segment` (`TranscriptSegment`)
- `audio-level` (`number` `0.0..1.0`)
- `falling-behind` (`boolean`)
- `model-status` (`ModelStatus`)
- `transcription-status` (`{ state, message }`)
- `mock-capture-finished` (`()`)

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
