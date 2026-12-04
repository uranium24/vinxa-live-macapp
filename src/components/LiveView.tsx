import { useEffect, useRef, useState } from "react";
import { formatMs } from "../hooks/useTranscript";
import type {
  AudioDeviceInfo,
  ModelStatus,
  TranscriptSegment,
  TranscriptionStatusPayload,
} from "../types/transcript";

interface LiveViewProps {
  segments: TranscriptSegment[];
  partial: TranscriptSegment | null;
  audioLevel: number;
  fallingBehind: boolean;
  status: TranscriptionStatusPayload;
  mockActive: boolean;
  modelStatus: ModelStatus | null;
  devices: AudioDeviceInfo[];
  selectedDevice: string;
  onSelectDevice: (name: string) => void;
  onRefreshDevices: () => void;
  onChooseModelFile: () => void;
  onStart: () => void;
  onStop: () => void;
  onStartMock: () => void;
  onClear: () => void;
  errorMsg: string | null;
}

export function LiveView({
  segments,
  partial,
  audioLevel,
  fallingBehind,
  status,
  mockActive,
  modelStatus,
  devices,
  selectedDevice,
  onSelectDevice,
  onRefreshDevices,
  onChooseModelFile,
  onStart,
  onStop,
  onStartMock,
  onClear,
  errorMsg,
}: LiveViewProps) {
  const isListening = status.state === "listening";
  const isLoading =
    status.state === "loading" || modelStatus?.status === "loading";
  const isActive = isListening || isLoading || mockActive;
  const modelMissingOrError =
    modelStatus !== null &&
    (modelStatus.status === "missing" || modelStatus.status === "error");

  const [elapsedSec, setElapsedSec] = useState(0);
  const [autoScroll, setAutoScroll] = useState(true);
  const [copied, setCopied] = useState(false);
  const feedRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!isListening && !mockActive) {
      return;
    }
    setElapsedSec(0);
    const id = window.setInterval(() => {
      setElapsedSec((prev) => prev + 1);
    }, 1000);
    return () => window.clearInterval(id);
  }, [isListening, mockActive]);

  useEffect(() => {
    if (autoScroll && feedRef.current) {
      feedRef.current.scrollTop = feedRef.current.scrollHeight;
    }
  }, [segments, partial, autoScroll]);

  function handleScroll() {
    const el = feedRef.current;
    if (!el) return;
    const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
    setAutoScroll(distance < 40);
  }

  async function handleCopy() {
    if (segments.length === 0) return;
    const formatted = segments
      .map(
        (s) =>
          `[${formatMs(s.start_ms)}] ${s.speaker}${s.language ? ` (${s.language})` : ""}: ${s.text}`,
      )
      .join("\n");
    try {
      await navigator.clipboard.writeText(formatted);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard unavailable
    }
  }

  function getStatusChip(): { label: string; tone: string } {
    if (isListening || mockActive) {
      return { label: "Listening", tone: "live" };
    }
    if (isLoading) {
      return { label: "Loading model...", tone: "warn" };
    }
    if (modelStatus?.status === "error" || status.state === "error") {
      return { label: "Model error", tone: "danger" };
    }
    if (modelStatus?.status === "missing") {
      return { label: "Model missing", tone: "danger" };
    }
    if (modelStatus?.status === "ready") {
      return { label: "Model ready", tone: "ok" };
    }
    return { label: "Checking model...", tone: "neutral" };
  }

  const chip = getStatusChip();
  const meterPct = Math.round(Math.min(1, Math.max(0, audioLevel)) * 100);

  return (
    <div className="view-shell">
      <header className="view-header">
        <div>
          <h1 className="view-title">Live Transcription</h1>
          <p className="view-subtitle">
            Local Whisper large-v3-turbo · Toggle floating overlay with{" "}
            <kbd>⌥⌘R</kbd>
          </p>
        </div>
        <span className={`status-chip ${chip.tone}`} role="status">
          <span className={`chip-dot ${chip.tone}`} aria-hidden="true" />
          {chip.label}
        </span>
      </header>

      {modelMissingOrError && modelStatus && (
        <div className="alert-banner danger row-between" role="alert">
          <div>
            <strong>
              {modelStatus.status === "missing"
                ? "Whisper large-v3-turbo model not found."
                : "Could not load Whisper model."}
            </strong>{" "}
            <span>
              {modelStatus.message ??
                "Select your local ggml-large-v3-turbo.bin file or set VINXA_WHISPER_MODEL_PATH."}
            </span>
          </div>
          <button
            type="button"
            className="btn-ghost"
            onClick={onChooseModelFile}
          >
            Choose model file...
          </button>
        </div>
      )}

      {fallingBehind && isListening && (
        <div className="alert-banner warn" role="status">
          Falling behind real time — merging audio windows to keep up.
        </div>
      )}

      {errorMsg && (
        <div className="alert-banner danger" role="alert">
          {errorMsg}
        </div>
      )}

      <section className="controls-bar" aria-label="Recording controls">
        <div className="primary-controls">
          {!isListening && !mockActive ? (
            <button
              type="button"
              className="btn-primary record-btn"
              onClick={onStart}
              disabled={modelMissingOrError || isLoading}
            >
              <span className="record-dot" aria-hidden="true" />
              {isLoading ? "Loading model..." : "Start"}
            </button>
          ) : (
            <button
              type="button"
              className="btn-danger record-btn"
              onClick={onStop}
              disabled={mockActive}
            >
              <span className="record-dot pulsing" aria-hidden="true" />
              Stop
            </button>
          )}

          <div className="timer-box" aria-label="Elapsed recording time">
            {formatMs(elapsedSec * 1000)}
          </div>

          <div className="meter-wrap" title="Microphone input level">
            <span className="meter-label">Mic</span>
            <div
              className="meter-track"
              role="progressbar"
              aria-label="Microphone input level"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={meterPct}
            >
              <div className="meter-fill" style={{ width: `${meterPct}%` }} />
            </div>
          </div>
        </div>

        <div className="secondary-controls">
          <label className="device-select-label">
            <span className="sr-only">Microphone device</span>
            <select
              className="select-input"
              value={selectedDevice}
              onChange={(e) => onSelectDevice(e.target.value)}
              disabled={isActive}
              aria-label="Microphone device"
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
            disabled={isActive}
            title="Refresh microphone list"
          >
            Refresh
          </button>
          {!isActive && (
            <button
              type="button"
              className="btn-ghost"
              onClick={onStartMock}
              title="Test UI pipeline without microphone"
            >
              Mock Demo
            </button>
          )}
        </div>
      </section>

      <section className="transcript-panel">
        <div className="transcript-toolbar">
          <span className="toolbar-count">
            {segments.length} {segments.length === 1 ? "segment" : "segments"}
          </span>
          <div className="toolbar-actions">
            <button
              type="button"
              className="btn-ghost"
              onClick={handleCopy}
              disabled={segments.length === 0}
            >
              {copied ? "Copied" : "Copy transcript"}
            </button>
            <button
              type="button"
              className="btn-ghost"
              onClick={onClear}
              disabled={segments.length === 0 && !partial}
            >
              Clear
            </button>
          </div>
        </div>

        <div className="transcript-feed-wrap">
          <div
            className="transcript-feed"
            ref={feedRef}
            onScroll={handleScroll}
            aria-live="polite"
          >
            {segments.length === 0 && !partial ? (
              <div className="empty-state">
                <p className="empty-headline">Press Start and speak</p>
                <p className="empty-hint">
                  Audio is captured from your microphone and transcribed
                  locally on your Mac with Whisper large-v3-turbo.
                </p>
              </div>
            ) : (
              <>
                {segments.map((seg, idx) => (
                  <article
                    key={`${seg.start_ms}-${idx}`}
                    className="segment-row"
                  >
                    <div className="segment-meta">
                      <span
                        className={`speaker-tag ${seg.speaker === "Me" ? "me" : "other"}`}
                      >
                        {seg.speaker}
                      </span>
                      <span className="timestamp-tag">
                        {formatMs(seg.start_ms)}
                      </span>
                      {seg.language && (
                        <span className="lang-badge">
                          {seg.language.toUpperCase()}
                        </span>
                      )}
                    </div>
                    <p className="segment-text">{seg.text}</p>
                  </article>
                ))}

                {partial && (
                  <article className="segment-row partial">
                    <div className="segment-meta">
                      <span className="speaker-tag me">{partial.speaker}</span>
                      <span className="timestamp-tag">
                        {formatMs(partial.start_ms)}
                      </span>
                      {partial.language && (
                        <span className="lang-badge">
                          {partial.language.toUpperCase()}
                        </span>
                      )}
                    </div>
                    <p className="segment-text partial-text">{partial.text}</p>
                  </article>
                )}
              </>
            )}
          </div>

          {!autoScroll && (
            <button
              type="button"
              className="jump-latest-btn"
              onClick={() => {
                setAutoScroll(true);
                if (feedRef.current) {
                  feedRef.current.scrollTop = feedRef.current.scrollHeight;
                }
              }}
            >
              Jump to latest
            </button>
          )}
        </div>
      </section>
    </div>
  );
}
