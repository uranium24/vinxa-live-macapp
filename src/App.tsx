import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { useTranscript } from "./hooks/useTranscript";
import { LiveView } from "./components/LiveView";
import { LibraryView } from "./components/LibraryView";
import { SettingsView } from "./components/SettingsView";
import type {
  AppSettings,
  AudioDeviceInfo,
  ModelStatus,
  ShortcutStatus,
  TranscriptSegment,
} from "./types/transcript";
import "./App.css";

type NavTab = "live" | "library" | "settings";

const SETTINGS_STORAGE_KEY = "vinxa-live.settings.v1";

function loadInitialSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<AppSettings>;
      return {
        language: typeof parsed.language === "string" ? parsed.language : "auto",
        deviceName:
          typeof parsed.deviceName === "string" ? parsed.deviceName : "",
        remoteDeviceName:
          typeof parsed.remoteDeviceName === "string"
            ? parsed.remoteDeviceName
            : "",
        remoteLabel:
          typeof parsed.remoteLabel === "string" && parsed.remoteLabel.trim()
            ? parsed.remoteLabel
            : "Remote",
      };
    }
  } catch {
    // Ignore invalid storage
  }
  return {
    language: "auto",
    deviceName: "",
    remoteDeviceName: "",
    remoteLabel: "Remote",
  };
}

function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("live");
  const [settings, setSettings] = useState<AppSettings>(loadInitialSettings);
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [polledModelStatus, setPolledModelStatus] =
    useState<ModelStatus | null>(null);
  const [shortcuts, setShortcuts] = useState<ShortcutStatus[]>([]);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const {
    segments,
    partial,
    audioLevel,
    fallingBehind,
    stateEvent,
    elapsedMs,
    liveModelStatus,
    mockActive,
    setMockActive,
    setStateEvent,
    relabelLocal,
    clear,
  } = useTranscript();

  const modelStatus = liveModelStatus ?? polledModelStatus;

  const refreshDevices = useCallback(async () => {
    try {
      const list = await invoke<AudioDeviceInfo[]>("list_audio_devices");
      setDevices(list);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const refreshModelStatus = useCallback(async () => {
    try {
      const info = await invoke<ModelStatus>("get_model_status");
      setPolledModelStatus(info);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const refreshShortcuts = useCallback(async () => {
    try {
      const list = await invoke<ShortcutStatus[]>("get_shortcut_statuses");
      setShortcuts(list);
    } catch {
      // Ignore outside Tauri runtime
    }
  }, []);

  useEffect(() => {
    refreshDevices();
    refreshModelStatus();
    refreshShortcuts();
  }, [refreshDevices, refreshModelStatus, refreshShortcuts]);

  useEffect(() => {
    try {
      localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
    } catch {
      // Ignore storage failure
    }
    invoke("set_capture_preferences", {
      deviceName: settings.deviceName || null,
      remoteDeviceName: settings.remoteDeviceName || null,
      remoteLabel: settings.remoteLabel || "Remote",
      language: settings.language === "auto" ? null : settings.language,
    }).catch(() => {});
  }, [settings]);

  useEffect(() => {
    if (stateEvent.state === "idle" && stateEvent.message) {
      setErrorMsg(stateEvent.message);
    }
  }, [stateEvent]);

  async function handleChooseModelFile() {
    setErrorMsg(null);
    try {
      const selected = await open({
        multiple: false,
        title: "Choose Whisper GGML/GGUF Model File",
        filters: [
          {
            name: "Whisper Models",
            extensions: ["bin", "gguf"],
          },
        ],
      });
      if (typeof selected === "string" && selected.trim()) {
        const next = await invoke<ModelStatus>("set_model_path", {
          path: selected,
        });
        setPolledModelStatus(next);
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleStart() {
    setErrorMsg(null);
    clear();
    try {
      await invoke<number>("start_transcription", {
        deviceName: settings.deviceName || null,
        remoteDeviceName: settings.remoteDeviceName || null,
        remoteLabel: settings.remoteLabel || "Remote",
        language: settings.language === "auto" ? null : settings.language,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
    }
  }

  async function handlePause() {
    setErrorMsg(null);
    try {
      await invoke("pause_transcription");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleResume() {
    setErrorMsg(null);
    try {
      await invoke("resume_transcription");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleStop() {
    setErrorMsg(null);
    try {
      await invoke("stop_transcription");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleStartMock() {
    setErrorMsg(null);
    clear();
    setMockActive(true);
    setStateEvent((prev) => ({
      ...prev,
      state: "listening",
      session_id: null,
      elapsed_ms: 0,
      message: "Running mock demo...",
    }));
    try {
      await invoke("start_mock_capture");
    } catch (err) {
      setMockActive(false);
      setStateEvent((prev) => ({
        ...prev,
        state: "idle",
        session_id: null,
        elapsed_ms: 0,
        message: null,
      }));
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleRelabelSegment(
    seg: TranscriptSegment,
    newSpeaker: string,
  ) {
    if (stateEvent.session_id !== null) {
      try {
        await invoke("relabel_segment", {
          sessionId: stateEvent.session_id,
          startMs: seg.start_ms,
          endMs: seg.end_ms,
          text: seg.text,
          newSpeaker,
        });
        return;
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    }
    relabelLocal(seg, newSpeaker);
  }

  async function handleUpdateShortcut(id: string, shortcut: string) {
    const updated = await invoke<ShortcutStatus[]>("update_shortcut", {
      id,
      shortcut,
    });
    setShortcuts(updated);
  }

  async function handleResetShortcuts() {
    const updated = await invoke<ShortcutStatus[]>("reset_shortcuts");
    setShortcuts(updated);
  }

  const overlayShortcut =
    shortcuts.find((s) => s.id === "toggle_overlay")?.display ?? "⌥⌘R";

  return (
    <div className="app-layout">
      <aside className="sidebar" aria-label="Main navigation">
        <div className="brand">
          <div className="brand-mark" aria-hidden="true">
            VL
          </div>
          <div>
            <div className="brand-name">Vinxa Live</div>
            <div className="brand-tag">Local Whisper</div>
          </div>
        </div>

        <nav className="nav-list">
          <button
            type="button"
            className={`nav-item ${activeTab === "live" ? "active" : ""}`}
            onClick={() => setActiveTab("live")}
            aria-current={activeTab === "live" ? "page" : undefined}
          >
            Live
          </button>
          <button
            type="button"
            className={`nav-item ${activeTab === "library" ? "active" : ""}`}
            onClick={() => setActiveTab("library")}
            aria-current={activeTab === "library" ? "page" : undefined}
          >
            Library
          </button>
          <button
            type="button"
            className={`nav-item ${activeTab === "settings" ? "active" : ""}`}
            onClick={() => setActiveTab("settings")}
            aria-current={activeTab === "settings" ? "page" : undefined}
          >
            Settings
          </button>
        </nav>

        <div className="sidebar-footer">
          <span>Overlay</span>
          <kbd>{overlayShortcut}</kbd>
        </div>
      </aside>

      <main className="main-area">
        {activeTab === "live" && (
          <LiveView
            segments={segments}
            partial={partial}
            audioLevel={audioLevel}
            fallingBehind={fallingBehind}
            stateEvent={stateEvent}
            elapsedMs={elapsedMs}
            mockActive={mockActive}
            modelStatus={modelStatus}
            shortcuts={shortcuts}
            devices={devices}
            selectedDevice={settings.deviceName}
            hasRemoteSource={Boolean(settings.remoteDeviceName)}
            remoteLabel={settings.remoteLabel}
            onSelectDevice={(deviceName) =>
              setSettings((prev) => ({ ...prev, deviceName }))
            }
            onRefreshDevices={refreshDevices}
            onChooseModelFile={handleChooseModelFile}
            onStart={handleStart}
            onPause={handlePause}
            onResume={handleResume}
            onStop={handleStop}
            onStartMock={handleStartMock}
            onRelabelSegment={handleRelabelSegment}
            onClear={clear}
            errorMsg={errorMsg}
          />
        )}

        {activeTab === "library" && <LibraryView />}

        {activeTab === "settings" && (
          <SettingsView
            settings={settings}
            onChange={setSettings}
            modelStatus={modelStatus}
            shortcuts={shortcuts}
            devices={devices}
            onRefreshDevices={refreshDevices}
            onRefreshModel={refreshModelStatus}
            onChooseModelFile={handleChooseModelFile}
            onUpdateShortcut={handleUpdateShortcut}
            onResetShortcuts={handleResetShortcuts}
          />
        )}
      </main>
    </div>
  );
}

export default App;
