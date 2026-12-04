import { formatBytes } from "../hooks/useTranscript";
import type {
  AppSettings,
  AudioDeviceInfo,
  ModelStatus,
} from "../types/transcript";

interface SettingsViewProps {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  modelStatus: ModelStatus | null;
  devices: AudioDeviceInfo[];
  onRefreshDevices: () => void;
  onRefreshModel: () => void;
  onChooseModelFile: () => void;
}

const LANGUAGE_OPTIONS = [
  { value: "auto", label: "Auto-detect (Multilingual)" },
  { value: "en", label: "English (en)" },
  { value: "hi", label: "Hindi (hi)" },
  { value: "es", label: "Spanish (es)" },
  { value: "fr", label: "French (fr)" },
  { value: "de", label: "German (de)" },
  { value: "ja", label: "Japanese (ja)" },
  { value: "zh", label: "Chinese (zh)" },
];

export function SettingsView({
  settings,
  onChange,
  modelStatus,
  devices,
  onRefreshDevices,
  onRefreshModel,
  onChooseModelFile,
}: SettingsViewProps) {
  function chipTone(status: string | undefined): string {
    if (status === "ready") return "ok";
    if (status === "loading") return "warn";
    return "danger";
  }

  function chipLabel(status: string | undefined): string {
    if (status === "ready") return "Ready";
    if (status === "loading") return "Loading...";
    if (status === "error") return "Error";
    return "Missing";
  }

  return (
    <div className="view-shell">
      <header className="view-header">
        <div>
          <h1 className="view-title">Settings</h1>
          <p className="view-subtitle">
            Configure your local Whisper model file, language, and microphone
          </p>
        </div>
      </header>

      <div className="settings-grid">
        <section className="settings-card">
          <div className="model-status-row">
            <h2 className="settings-card-title">Whisper Model File</h2>
            {modelStatus && (
              <span className={`status-chip ${chipTone(modelStatus.status)}`}>
                {chipLabel(modelStatus.status)}
              </span>
            )}
          </div>
          <p className="settings-desc">
            Uses your existing local Whisper model (Metal accelerated on Apple
            Silicon). Resolution order: <code>VINXA_WHISPER_MODEL_PATH</code>,
            saved path below, then common local directories.
          </p>

          {modelStatus && (
            <div className="model-status-box">
              <p className="path-note">
                <strong>Path:</strong>{" "}
                {modelStatus.path ?? "No large-v3-turbo model found"}
              </p>
              <p className="path-note">
                <strong>Size:</strong> {formatBytes(modelStatus.file_size_bytes)}
                {modelStatus.format ? ` · Format: ${modelStatus.format}` : ""}
              </p>
              {modelStatus.message && (
                <p className="muted-note">{modelStatus.message}</p>
              )}
            </div>
          )}

          <div className="toolbar-actions">
            <button
              type="button"
              className="btn-primary small-btn"
              onClick={onChooseModelFile}
            >
              Choose model file...
            </button>
            <button
              type="button"
              className="btn-ghost"
              onClick={onRefreshModel}
            >
              Recheck
            </button>
          </div>
        </section>

        <section className="settings-card">
          <h2 className="settings-card-title">Language</h2>
          <p className="settings-desc">
            Runs Whisper transcribe task (not translate). Auto-detect works
            across English, Hindi, Spanish, and more.
          </p>

          <label className="field-label">
            <span>Transcription language</span>
            <select
              className="select-input"
              value={settings.language}
              onChange={(e) =>
                onChange({ ...settings, language: e.target.value })
              }
            >
              {LANGUAGE_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
          </label>
        </section>

        <section className="settings-card">
          <h2 className="settings-card-title">Microphone</h2>
          <p className="settings-desc">
            Choose the input device used when you press Start.
          </p>

          <div className="field-row">
            <label className="field-label grow">
              <span>Input device</span>
              <select
                className="select-input"
                value={settings.deviceName}
                onChange={(e) =>
                  onChange({ ...settings, deviceName: e.target.value })
                }
              >
                <option value="">System Default Mic</option>
                {devices.map((d) => (
                  <option key={d.name} value={d.name}>
                    {d.name}
                    {d.is_default ? " (Default)" : ""}
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              className="btn-ghost"
              onClick={onRefreshDevices}
            >
              Refresh
            </button>
          </div>
        </section>
      </div>
    </div>
  );
}
