import { useState } from "react";
import { formatBytes } from "../hooks/useTranscript";
import type {
  AppSettings,
  AudioDeviceInfo,
  ModelStatus,
  ShortcutStatus,
} from "../types/transcript";

interface SettingsViewProps {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  modelStatus: ModelStatus | null;
  shortcuts: ShortcutStatus[];
  devices: AudioDeviceInfo[];
  onRefreshDevices: () => void;
  onRefreshModel: () => void;
  onChooseModelFile: () => void;
  onUpdateShortcut: (id: string, accelerator: string) => Promise<void>;
  onResetShortcuts: () => Promise<void>;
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

function keyEventToAccelerator(e: React.KeyboardEvent): string | null {
  const ignored = ["Meta", "Alt", "Control", "Shift", "CapsLock", "Escape"];
  if (ignored.includes(e.key)) return null;

  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Cmd");
  if (mods.length === 0) return null;

  let keyName = "";
  if (e.code.startsWith("Key")) {
    keyName = e.code.slice(3);
  } else if (e.code.startsWith("Digit")) {
    keyName = e.code.slice(5);
  } else if (/^F([1-9]|1[0-2])$/.test(e.code)) {
    keyName = e.code;
  } else if (e.code === "Space") {
    keyName = "Space";
  } else {
    return null;
  }

  return [...mods, keyName].join("+");
}

export function SettingsView({
  settings,
  onChange,
  modelStatus,
  shortcuts,
  devices,
  onRefreshDevices,
  onRefreshModel,
  onChooseModelFile,
  onUpdateShortcut,
  onResetShortcuts,
}: SettingsViewProps) {
  const [rebindingId, setRebindingId] = useState<string | null>(null);
  const [shortcutError, setShortcutError] = useState<string | null>(null);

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

  async function handleShortcutKeyDown(
    e: React.KeyboardEvent<HTMLButtonElement>,
    id: string,
  ) {
    e.preventDefault();
    e.stopPropagation();

    if (e.key === "Escape") {
      setRebindingId(null);
      return;
    }

    const accel = keyEventToAccelerator(e);
    if (!accel) {
      setShortcutError(
        "Press a modifier (⌘, ⌥, ⌃, or ⇧) together with A-Z, 0-9, F1-F12, or Space.",
      );
      return;
    }

    setShortcutError(null);
    setRebindingId(null);
    try {
      await onUpdateShortcut(id, accel);
    } catch (err) {
      setShortcutError(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="view-shell">
      <header className="view-header">
        <div>
          <h1 className="view-title">Settings</h1>
          <p className="view-subtitle">
            Configure your local Whisper model file, audio sources, shortcuts,
            and language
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
          <h2 className="settings-card-title">Audio Sources</h2>
          <p className="settings-desc">
            Microphone audio is tagged <strong>Me</strong>. Optionally select a
            virtual loopback input (such as <strong>BlackHole 2ch</strong>) as
            the Remote source to separate call participants from your mic.
          </p>

          <div className="field-row">
            <label className="field-label grow">
              <span>Microphone (Me)</span>
              <select
                className="select-input full-width"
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

          <div className="field-row">
            <label className="field-label grow">
              <span>Remote source (Optional, e.g. BlackHole 2ch)</span>
              <select
                className="select-input full-width"
                value={settings.remoteDeviceName}
                onChange={(e) =>
                  onChange({ ...settings, remoteDeviceName: e.target.value })
                }
              >
                <option value="">None (Mic only)</option>
                {devices.map((d) => (
                  <option key={d.name} value={d.name}>
                    {d.name}
                  </option>
                ))}
              </select>
            </label>

            <label className="field-label">
              <span>Remote label</span>
              <input
                type="text"
                className="search-input remote-label-input"
                value={settings.remoteLabel}
                placeholder="Remote"
                onChange={(e) =>
                  onChange({ ...settings, remoteLabel: e.target.value })
                }
              />
            </label>
          </div>
        </section>

        <section className="settings-card">
          <div className="model-status-row">
            <h2 className="settings-card-title">Shortcuts</h2>
            <button
              type="button"
              className="btn-ghost small"
              onClick={() => {
                setShortcutError(null);
                onResetShortcuts();
              }}
            >
              Reset Defaults
            </button>
          </div>
          <p className="settings-desc">
            Global hotkeys work from anywhere on macOS. Click Rebind and press
            a new key combination (or Esc to cancel).
          </p>

          {shortcutError && (
            <div className="alert-banner danger" role="alert">
              {shortcutError}
            </div>
          )}

          <div className="shortcut-list">
            {shortcuts.map((sc) => {
              const isRebinding = rebindingId === sc.id;
              return (
                <div key={sc.id} className="shortcut-row">
                  <div className="shortcut-info">
                    <span className="shortcut-name">{sc.label}</span>
                    {!sc.registered && sc.error && (
                      <span className="shortcut-error">{sc.error}</span>
                    )}
                  </div>
                  <div className="shortcut-actions">
                    <span
                      className={`status-chip ${sc.registered ? "ok" : "danger"}`}
                    >
                      {sc.registered ? "Active" : "Conflict"}
                    </span>
                    <kbd>{sc.display}</kbd>
                    <button
                      type="button"
                      className={`btn-ghost small ${isRebinding ? "rebind-active" : ""}`}
                      onClick={() => {
                        setShortcutError(null);
                        setRebindingId(isRebinding ? null : sc.id);
                      }}
                      onKeyDown={(e) => {
                        if (isRebinding) {
                          handleShortcutKeyDown(e, sc.id);
                        }
                      }}
                    >
                      {isRebinding ? "Press keys..." : "Rebind"}
                    </button>
                  </div>
                </div>
              );
            })}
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
      </div>
    </div>
  );
}
