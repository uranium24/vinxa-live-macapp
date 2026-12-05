import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatMs, useTranscript } from "../hooks/useTranscript";
import type { ShortcutStatus, TranscriptSegment } from "../types/transcript";
import "./Overlay.css";

function Overlay() {
  const { segments, partial, stateEvent, relabelLocal } = useTranscript();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [autoScroll, setAutoScroll] = useState(true);
  const [shortcuts, setShortcuts] = useState<ShortcutStatus[]>([]);
  const [micBannerDismissed, setMicBannerDismissed] = useState(false);

  const handleClose = useCallback(async () => {
    try {
      await invoke("hide_overlay");
    } catch (err) {
      console.error("Failed to hide overlay:", err);
    }
  }, []);

  useEffect(() => {
    invoke<ShortcutStatus[]>("get_shortcut_statuses")
      .then(setShortcuts)
      .catch(() => {});
  }, []);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        void handleClose();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleClose]);

  function handleScroll() {
    const el = scrollRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    setAutoScroll(distanceFromBottom < 36);
  }

  useEffect(() => {
    if (autoScroll && scrollRef.current) {
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    }
  }, [segments, partial, autoScroll]);

  const phase = stateEvent.state;
  const isListening = phase === "listening";
  const isPaused = phase === "paused";
  const isStopping = phase === "stopping";

  function shortcutHint(id: string, fallback: string): string {
    return shortcuts.find((s) => s.id === id)?.display ?? fallback;
  }

  function stopDragPropagation(e: React.MouseEvent) {
    e.stopPropagation();
  }

  async function handleToggleSpeaker(seg: TranscriptSegment) {
    const nextSpeaker = seg.speaker === "Me" ? "Remote" : "Me";
    if (stateEvent.session_id !== null) {
      try {
        await invoke("relabel_segment", {
          sessionId: stateEvent.session_id,
          startMs: seg.start_ms,
          endMs: seg.end_ms,
          text: seg.text,
          newSpeaker: nextSpeaker,
        });
        return;
      } catch (err) {
        console.error("Failed to relabel segment:", err);
      }
    }
    relabelLocal(seg, nextSpeaker);
  }

  return (
    <div className="overlay-container">
      <header className="overlay-header">
        <div className="overlay-title-group" data-tauri-drag-region>
          <span
            className={`overlay-dot ${isListening ? "live" : isPaused ? "paused" : ""}`}
            aria-hidden="true"
            data-tauri-drag-region
          />
          <span className="overlay-title" data-tauri-drag-region>
            Live Transcript
          </span>
          {isPaused && (
            <span className="overlay-paused-badge" data-tauri-drag-region>
              Paused
            </span>
          )}
        </div>

        <div className="overlay-controls" onMouseDown={stopDragPropagation}>
          <button
            type="button"
            className="overlay-ctrl-btn primary"
            onMouseDown={stopDragPropagation}
            onClick={() => invoke("start_transcription").catch(() => {})}
            disabled={phase !== "idle"}
            title={`Start (${shortcutHint("start_transcription", "⌥⌘S")})`}
          >
            Start
          </button>
          <button
            type="button"
            className="overlay-ctrl-btn"
            onMouseDown={stopDragPropagation}
            onClick={() =>
              invoke(
                isPaused ? "resume_transcription" : "pause_transcription",
              ).catch(() => {})
            }
            disabled={!isListening && !isPaused}
            title={`${isPaused ? "Resume" : "Pause"} (${shortcutHint("toggle_pause", "⌥⌘P")})`}
          >
            {isPaused ? "Resume" : "Pause"}
          </button>
          <button
            type="button"
            className="overlay-ctrl-btn danger"
            onMouseDown={stopDragPropagation}
            onClick={() => invoke("stop_transcription").catch(() => {})}
            disabled={!isListening && !isPaused}
            title={`Stop (${shortcutHint("stop_transcription", "⌥⌘X")})`}
          >
            {isStopping ? "..." : "Stop"}
          </button>
          <button
            type="button"
            className="overlay-close-btn"
            onMouseDown={stopDragPropagation}
            onClick={handleClose}
            aria-label="Hide live transcript overlay"
            title={`Hide overlay (Esc or ${shortcutHint("toggle_overlay", "⌥⌘R")})`}
          >
            ×
          </button>
        </div>
      </header>

      {!stateEvent.has_remote && !micBannerDismissed && (
        <div className="overlay-mic-banner" role="status">
          <span>
            Mic only: speaker audio may be labelled as Me. Use headphones or set
            a Remote source in Settings.
          </span>
          <button
            type="button"
            className="overlay-banner-dismiss"
            onClick={() => setMicBannerDismissed(true)}
            aria-label="Dismiss mic-only warning"
          >
            ×
          </button>
        </div>
      )}

      <div
        className="overlay-transcript"
        ref={scrollRef}
        onScroll={handleScroll}
        aria-live="polite"
      >
        {segments.length === 0 && !partial ? (
          <p className="overlay-empty">
            {isListening
              ? "Listening... speak into your microphone."
              : isPaused
                ? "Paused — press Resume or ⌥⌘P to continue."
                : "Press Start or ⌥⌘S to begin transcribing."}
          </p>
        ) : (
          <>
            {segments.map((segment, index) => {
              const isMe = segment.speaker === "Me";
              return (
                <div
                  key={`${segment.start_ms}-${index}`}
                  className={`overlay-segment ${isMe ? "align-me" : "align-remote"}`}
                >
                  <div className="overlay-meta">
                    <button
                      type="button"
                      className={`overlay-speaker-btn ${isMe ? "me" : "other"}`}
                      onClick={() => void handleToggleSpeaker(segment)}
                      title="Click to toggle speaker (Me / Remote)"
                    >
                      {segment.speaker}
                    </button>
                    <span className="overlay-time">
                      {formatMs(segment.start_ms)}
                    </span>
                    {segment.language && (
                      <span className="overlay-lang">
                        {segment.language.toUpperCase()}
                      </span>
                    )}
                  </div>
                  <p className="overlay-text">{segment.text}</p>
                </div>
              );
            })}

            {partial && (
              <div
                className={`overlay-segment partial ${partial.speaker === "Me" ? "align-me" : "align-remote"}`}
              >
                <div className="overlay-meta">
                  <span
                    className={`overlay-speaker ${partial.speaker === "Me" ? "me" : "other"}`}
                  >
                    {partial.speaker}
                  </span>
                  <span className="overlay-time">
                    {formatMs(partial.start_ms)}
                  </span>
                  {partial.language && (
                    <span className="overlay-lang">
                      {partial.language.toUpperCase()}
                    </span>
                  )}
                </div>
                <p className="overlay-text partial-text">{partial.text}</p>
              </div>
            )}
          </>
        )}
      </div>

      {!autoScroll && (
        <button
          type="button"
          className="overlay-jump-btn"
          onClick={() => {
            setAutoScroll(true);
            if (scrollRef.current) {
              scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
            }
          }}
        >
          Jump to latest
        </button>
      )}
    </div>
  );
}

export default Overlay;
