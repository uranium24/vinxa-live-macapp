import { useEffect, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { formatMs, useTranscript } from "../hooks/useTranscript";
import "./Overlay.css";

function Overlay() {
  const { segments, partial, status } = useTranscript();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [autoScroll, setAutoScroll] = useState(true);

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

  async function handleClose() {
    try {
      await getCurrentWebviewWindow().hide();
    } catch {
      // Ignore outside Tauri runtime
    }
  }

  const isListening = status.state === "listening";

  return (
    <div className="overlay-container">
      <header className="overlay-header" data-tauri-drag-region>
        <div className="overlay-title-group" data-tauri-drag-region>
          <span
            className={`overlay-dot ${isListening ? "live" : ""}`}
            aria-hidden="true"
          />
          <span className="overlay-title" data-tauri-drag-region>
            Live Transcript
          </span>
        </div>
        <button
          type="button"
          className="overlay-close-btn"
          onClick={handleClose}
          aria-label="Hide live transcript overlay"
        >
          Close
        </button>
      </header>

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
              : "Press Start in Vinxa Live to begin transcribing."}
          </p>
        ) : (
          <>
            {segments.map((segment, index) => {
              const isMe = segment.speaker === "Me";
              return (
                <div
                  key={`${segment.start_ms}-${index}`}
                  className="overlay-segment"
                >
                  <div className="overlay-meta">
                    <span
                      className={`overlay-speaker ${isMe ? "me" : "other"}`}
                    >
                      {segment.speaker}
                    </span>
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
              <div className="overlay-segment partial">
                <div className="overlay-meta">
                  <span className="overlay-speaker me">{partial.speaker}</span>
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
