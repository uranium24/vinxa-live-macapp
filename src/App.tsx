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
      };
    }
  } catch {
    // Ignore invalid storage
  }
  return {
    language: "auto",
    deviceName: "",
  };
}

function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("live");
  const [settings, setSettings] = useState<AppSettings>(loadInitialSettings);
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [polledModelStatus, setPolledModelStatus] =
    useState<ModelStatus | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const {
    segments,
    partial,
    audioLevel,
    fallingBehind,
    status,
    liveModelStatus,
    mockActive,
    setMockActive,
    setStatus,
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

  useEffect(() => {
    refreshDevices();
    refreshModelStatus();
  }, [refreshDevices, refreshModelStatus]);

  useEffect(() => {
    try {
      localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
    } catch {
      // Ignore storage failure
    }
  }, [settings]);

  useEffect(() => {
    if (status.state === "error" && status.message) {
      setErrorMsg(status.message);
    }
  }, [status]);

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
        language: settings.language === "auto" ? null : settings.language,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      setStatus({ state: "error", message: msg });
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
    setStatus({ state: "listening", message: "Running mock demo..." });
    try {
      await invoke("start_mock_capture");
    } catch (err) {
      setMockActive(false);
      setStatus({ state: "idle", message: null });
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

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
          <kbd>⌥⌘R</kbd>
        </div>
      </aside>

      <main className="main-area">
        {activeTab === "live" && (
          <LiveView
            segments={segments}
            partial={partial}
            audioLevel={audioLevel}
            fallingBehind={fallingBehind}
            status={status}
            mockActive={mockActive}
            modelStatus={modelStatus}
            devices={devices}
            selectedDevice={settings.deviceName}
            onSelectDevice={(deviceName) =>
              setSettings((prev) => ({ ...prev, deviceName }))
            }
            onRefreshDevices={refreshDevices}
            onChooseModelFile={handleChooseModelFile}
            onStart={handleStart}
            onStop={handleStop}
            onStartMock={handleStartMock}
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
            devices={devices}
            onRefreshDevices={refreshDevices}
            onRefreshModel={refreshModelStatus}
            onChooseModelFile={handleChooseModelFile}
          />
        )}
      </main>
    </div>
  );
}

export default App;
