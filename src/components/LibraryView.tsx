import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatMs } from "../hooks/useTranscript";
import type { Session, TranscriptSegment } from "../types/transcript";

function formatSessionDate(unixSec: number): string {
  if (!unixSec) return "Unknown date";
  return new Date(unixSec * 1000).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function formatDuration(sec: number): string {
  if (sec < 60) return `${sec}s`;
  const mins = Math.floor(sec / 60);
  const rem = sec % 60;
  return `${mins}m ${rem}s`;
}

export function LibraryView() {
  const [sessions, setSessions] = useState<Session[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  async function fetchSessions(query: string) {
    setLoading(true);
    setErrorMsg(null);
    try {
      const trimmed = query.trim();
      const rows = trimmed
        ? await invoke<Session[]>("search_transcripts", { query: trimmed })
        : await invoke<Session[]>("list_sessions");
      setSessions(rows);
      if (selectedId !== null && !rows.some((s) => s.id === selectedId)) {
        setSelectedId(null);
        setSegments([]);
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    const timer = window.setTimeout(() => {
      fetchSessions(searchQuery);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchQuery]);

  async function handleSelectSession(session: Session) {
    setSelectedId(session.id);
    setConfirmDeleteId(null);
    setErrorMsg(null);
    try {
      const rows = await invoke<TranscriptSegment[]>("load_segments", {
        sessionId: session.id,
      });
      setSegments(rows);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleDelete(sessionId: number) {
    setErrorMsg(null);
    try {
      await invoke("delete_session", { sessionId });
      setConfirmDeleteId(null);
      if (selectedId === sessionId) {
        setSelectedId(null);
        setSegments([]);
      }
      await fetchSessions(searchQuery);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleCopySession() {
    if (segments.length === 0) return;
    const text = segments
      .map(
        (s) =>
          `[${formatMs(s.start_ms)}] ${s.speaker}${s.language ? ` (${s.language})` : ""}: ${s.text}`,
      )
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Ignore clipboard failure
    }
  }

  async function handleRelabelSegment(seg: TranscriptSegment) {
    if (selectedId === null) return;
    const nextSpeaker = seg.speaker === "Me" ? "Remote" : "Me";
    setErrorMsg(null);
    try {
      await invoke("relabel_segment", {
        sessionId: selectedId,
        startMs: seg.start_ms,
        endMs: seg.end_ms,
        text: seg.text,
        newSpeaker: nextSpeaker,
      });
      setSegments((prev) =>
        prev.map((item) =>
          item.start_ms === seg.start_ms &&
          item.end_ms === seg.end_ms &&
          item.text === seg.text
            ? { ...item, speaker: nextSpeaker }
            : item,
        ),
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  const selectedSession = sessions.find((s) => s.id === selectedId) ?? null;

  return (
    <div className="view-shell">
      <header className="view-header">
        <div>
          <h1 className="view-title">Session Library</h1>
          <p className="view-subtitle">
            Encrypted locally with SQLCipher · Full-text search via FTS5
          </p>
        </div>
      </header>

      <div className="search-row">
        <input
          type="search"
          className="search-input"
          placeholder="Search transcripts..."
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          aria-label="Search saved transcripts"
        />
        <button
          type="button"
          className="btn-ghost"
          onClick={() => fetchSessions(searchQuery)}
        >
          Refresh
        </button>
      </div>

      {errorMsg && (
        <div className="alert-banner danger" role="alert">
          {errorMsg}
        </div>
      )}

      <div className="library-split">
        <div className="session-list" role="list" aria-label="Saved sessions">
          {loading && sessions.length === 0 ? (
            <p className="muted-note">Loading sessions...</p>
          ) : sessions.length === 0 ? (
            <p className="muted-note">
              {searchQuery.trim()
                ? "No matching transcripts found."
                : "No saved sessions yet. Start a recording in Live view."}
            </p>
          ) : (
            sessions.map((session) => {
              const active = session.id === selectedId;
              const confirming = confirmDeleteId === session.id;
              return (
                <div
                  key={session.id}
                  role="listitem"
                  className={`session-item ${active ? "selected" : ""}`}
                >
                  <button
                    type="button"
                    className="session-select-btn"
                    onClick={() => handleSelectSession(session)}
                  >
                    <span className="session-title">{session.title}</span>
                    <span className="session-meta">
                      {formatSessionDate(session.started_at)} ·{" "}
                      {formatDuration(session.duration_sec)}
                    </span>
                  </button>

                  {!confirming ? (
                    <button
                      type="button"
                      className="btn-ghost danger-text"
                      onClick={() => setConfirmDeleteId(session.id)}
                      aria-label={`Delete ${session.title}`}
                    >
                      Delete
                    </button>
                  ) : (
                    <div className="confirm-delete">
                      <button
                        type="button"
                        className="btn-danger small"
                        onClick={() => handleDelete(session.id)}
                      >
                        Confirm
                      </button>
                      <button
                        type="button"
                        className="btn-ghost small"
                        onClick={() => setConfirmDeleteId(null)}
                      >
                        Cancel
                      </button>
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>

        <div className="session-detail">
          {!selectedSession ? (
            <div className="empty-state">
              <p className="empty-headline">Select a session</p>
              <p className="empty-hint">
                Choose a saved session on the left to inspect its transcript.
              </p>
            </div>
          ) : (
            <>
              <div className="detail-header">
                <div>
                  <h2 className="detail-title">{selectedSession.title}</h2>
                  <p className="session-meta">
                    {formatSessionDate(selectedSession.started_at)} ·{" "}
                    {formatDuration(selectedSession.duration_sec)}
                  </p>
                </div>
                <button
                  type="button"
                  className="btn-ghost"
                  onClick={handleCopySession}
                  disabled={segments.length === 0}
                >
                  {copied ? "Copied" : "Copy"}
                </button>
              </div>

              <div className="detail-segments">
                {segments.length === 0 ? (
                  <p className="muted-note">
                    No finalized segments saved in this session.
                  </p>
                ) : (
                  segments.map((seg, idx) => {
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
                            onClick={() => handleRelabelSegment(seg)}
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
                  })
                )}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
