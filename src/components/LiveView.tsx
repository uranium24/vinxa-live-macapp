import { useEffect, useRef, useState } from "react";
import { formatMs } from "../hooks/useTranscript";
import type {
  AudioDeviceInfo,
  ModelStatus,
  ShortcutStatus,
  TranscriptSegment,
  TranscriptionStateEvent,
} from "../types/transcript";

interface LiveViewProps {
  segments: TranscriptSegment[];
  partial: TranscriptSegment | null;
  audioLevel: number;
  fallingBehind: boolean;
  stateEvent: TranscriptionStateEvent;
  elapsedMs: number;
  mockActive: boolean;
  modelStatus: ModelStatus | null;
  shortcuts: ShortcutStatus[];
  devices: AudioDeviceInfo[];
  selectedDevice: string;
  hasRemoteSource: boolean;
  remoteLabel: string;
  onSelectDevice: (name: string) => void;
  onRefreshDevices: () => void;
  onChooseModelFile: () => void;
  onStart: () => void;
  onPause: () => void;
  onResume: () => void;
  onStop: () => void;
  onStartMock: () => void;
  onRelabelSegment: (seg: TranscriptSegment, newSpeaker: string) => void;
  onClear: () => void;
  errorMsg: string | null;
}

export function LiveView({
  segments,
  partial,
  audioLevel,
  fallingBehind,
  stateEvent,
  elapsedMs,
  mockActive,
  modelStatus,
  shortcuts,
  devices,
  selectedDevice,
  hasRemoteSource,
  remoteLabel,
  onSelectDevice,
  onRefreshDevices,
  onChooseModelFile,
  onStart,
  onPause,
  onResume,
  onStop,
  onStartMock,
  onRelabelSegment,
  onClear,
  errorMsg,
}: LiveViewProps) {
  const phase = stateEvent.state;
  const isListening = phase === "listening";
  const isPaused = phase === "paused";
  const isStopping = phase === "stopping";
  const isModelLoading =
    phase === "loading" || modelStatus?.status === "loading";
  const isSessionOpen = isListening || isPaused || isStopping;
  const isBusy = isSessionOpen || isModelLoading || mockActive;
  const modelMissingOrError =
    modelStatus !== null &&
    (modelStatus.status === "missing" || modelStatus.status === "error");

  const [autoScroll, setAutoScroll] = useState(true);
  const [copied, setCopied] = useState(false);
  const [micBannerDismissed, setMicBannerDismissed] = useState(false);
  const feedRef = useRef<HTMLDivElement | null>(null);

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

  function shortcutDisplay(id: string, fallback: string): string {
    return shortcuts.find((s) => s.id === id)?.display ?? fallback;
  }

  function getStatusChip(): { label: string; tone: string } {
    if (isListening || mockActive) {
      return { label: "Listening", tone: "live" };
    }
    if (isPaused) {
      return { label: "Paused", tone: "paused" };
    }
    if (isStopping) {
      return { label: "Stopping...", tone: "warn" };
    }
    if (isModelLoading) {
      return { label: "Loading model...", tone: "warn" };
    }
    if (modelStatus?.status === "error") {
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

  function toggleSpeaker(seg: TranscriptSegment) {
    const targetRemote = remoteLabel.trim() || "Remote";
    const nextSpeaker = seg.speaker === "Me" ? targetRemote : "Me";
    onRelabelSegment(seg, nextSpeaker);
  }

  const chip = getStatusChip();
  const meterPct = Math.round(Math.min(1, Math.max(0, audioLevel)) * 100);
  const startKey = shortcutDisplay("start_transcription", "⌥⌘S");
  const pauseKey = shortcutDisplay("toggle_pause", "⌥⌘P");
  const stopKey = shortcutDisplay("stop_transcription", "⌥⌘X");
  const overlayKey = shortcutDisplay("toggle_overlay", "⌥⌘R");

  return (
    <div className="view-shell">
      <header className="view-header">
        <div>
          <h1 className="view-title">Live Transcription</h1>
          <p className="view-subtitle">
            Local Whisper large-v3-turbo · Toggle floating overlay with{" "}
            <kbd>{overlayKey}</kbd>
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

      {!hasRemoteSource && !micBannerDismissed && (
        <div className="alert-banner info row-between" role="status">
          <span>
            Mic only: speaker audio may be labelled as Me. Use headphones or set
            a Remote source in Settings.
          </span>
          <button
            type="button"
            className="btn-ghost small"
            onClick={() => setMicBannerDismissed(true)}
            aria-label="Dismiss mic-only notice"
          >
            Dismiss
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
          <button
            type="button"
            className="btn-primary record-btn"
            onClick={onStart}
            disabled={isBusy || modelMissingOrError}
            title={`Start transcription (${startKey})`}
          >
            <span className="record-dot" aria-hidden="true" />
            {isModelLoading ? "Loading..." : "Start"}
          </button>

          <button
            type="button"
            className={`btn-ghost control-btn ${isPaused ? "resume-highlight" : ""}`}
            onClick={isPaused ? onResume : onPause}
            disabled={!isListening && !isPaused}
            title={`${isPaused ? "Resume" : "Pause"} transcription (${pauseKey})`}
          >
            {isPaused ? "Resume" : "Pause"}
          </button>

          <button
            type="button"
            className="btn-danger control-btn"
            onClick={onStop}
            disabled={(!isListening && !isPaused) || mockActive}
            title={`Stop & save session (${stopKey})`}
          >
            {isStopping ? "Saving..." : "Stop"}
          </button>

          <div className="timer-box" aria-label="Elapsed recording time">
            {formatMs(elapsedMs)}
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
              disabled={isBusy}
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
            disabled={isBusy}
            title="Refresh microphone list"
          >
            Refresh
          </button>
          {!isBusy && (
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
            {segments.length > 0 && " · Click a speaker badge to relabel"}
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
                  Audio is captured locally and transcribed on your Mac with
                  Whisper large-v3-turbo.
                </p>
              </div>
            ) : (
              <>
                {segments.map((seg, idx) => {
                  const isMe = seg.speaker === "Me";
                  return (
                    <article
                      key={`${seg.start_ms}-${idx}`}
                      className={`segment-row bubble ${isMe ? "align-me" : "align-remote"}`}
                    >
                      <div className="segment-meta">
                        <button
                          type="button"
                          className={`speaker-toggle-btn ${isMe ? "me" : "other"}`}
                          onClick={() => toggleSpeaker(seg)}
                          title="Click to toggle speaker (Me / Remote)"
                        >
                          {seg.speaker}
                        </button>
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
                  );
                })}

                {partial && (
                  <article
                    className={`segment-row bubble partial ${partial.speaker === "Me" ? "align-me" : "align-remote"}`}
                  >
                    <div className="segment-meta">
                      <span
                        className={`speaker-tag ${partial.speaker === "Me" ? "me" : "other"}`}
                      >
                        {partial.speaker}
                      </span>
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
