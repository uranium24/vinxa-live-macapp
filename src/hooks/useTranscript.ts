import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  ModelStatus,
  SegmentRelabeledEvent,
  TranscriptSegment,
  TranscriptionStateEvent,
} from "../types/transcript";

export function formatMs(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return "Unknown size";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(1)} MB`;
}

export function useTranscript() {
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [partial, setPartial] = useState<TranscriptSegment | null>(null);
  const [audioLevel, setAudioLevel] = useState<number>(0);
  const [fallingBehind, setFallingBehind] = useState<boolean>(false);
  const [stateEvent, setStateEvent] = useState<TranscriptionStateEvent>({
    state: "idle",
    session_id: null,
    elapsed_ms: 0,
    has_remote: false,
    message: null,
  });
  const [elapsedMs, setElapsedMs] = useState<number>(0);
  const [liveModelStatus, setLiveModelStatus] = useState<ModelStatus | null>(
    null,
  );
  const [mockActive, setMockActive] = useState<boolean>(false);

  useEffect(() => {
    let isMounted = true;
    const unlisteners: Array<() => void> = [];

    invoke<TranscriptionStateEvent>("get_transcription_state")
      .then((initial) => {
        if (isMounted) {
          setStateEvent(initial);
          setElapsedMs(initial.elapsed_ms);
        }
      })
      .catch(() => {
        // Ignore outside Tauri runtime
      });

    Promise.all([
      listen<TranscriptSegment>("transcript-partial", (event) => {
        if (!isMounted) return;
        setPartial(event.payload);
      }),
      listen<TranscriptSegment>("transcript-segment", (event) => {
        if (!isMounted) return;
        setPartial(null);
        setSegments((prev) => {
          const next = [...prev, event.payload];
          next.sort((a, b) => a.start_ms - b.start_ms);
          return next;
        });
      }),
      listen<SegmentRelabeledEvent>("segment-relabeled", (event) => {
        if (!isMounted) return;
        const p = event.payload;
        setSegments((prev) =>
          prev.map((seg) =>
            seg.start_ms === p.start_ms &&
            seg.end_ms === p.end_ms &&
            seg.text === p.text
              ? { ...seg, speaker: p.speaker }
              : seg,
          ),
        );
      }),
      listen<number>("audio-level", (event) => {
        if (!isMounted) return;
        setAudioLevel(typeof event.payload === "number" ? event.payload : 0);
      }),
      listen<boolean>("falling-behind", (event) => {
        if (!isMounted) return;
        setFallingBehind(Boolean(event.payload));
      }),
      listen<TranscriptionStateEvent>("transcription-state", (event) => {
        if (!isMounted) return;
        setStateEvent(event.payload);
        setElapsedMs(event.payload.elapsed_ms);
        if (event.payload.state !== "listening") {
          setPartial(null);
          if (event.payload.state === "idle") {
            setFallingBehind(false);
          }
        }
      }),
      listen<ModelStatus>("model-status", (event) => {
        if (!isMounted) return;
        setLiveModelStatus(event.payload);
      }),
      listen("mock-capture-finished", () => {
        if (!isMounted) return;
        setMockActive(false);
        setStateEvent((prev) => ({
          ...prev,
          state: "idle",
          session_id: null,
          elapsed_ms: 0,
          message: null,
        }));
      }),
    ]).then((fns) => {
      if (isMounted) {
        unlisteners.push(...fns);
      } else {
        fns.forEach((fn) => fn());
      }
    });

    return () => {
      isMounted = false;
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (stateEvent.state !== "listening" && !mockActive) {
      return;
    }
    const baseMs = stateEvent.elapsed_ms;
    const syncedAt = Date.now();
    const id = window.setInterval(() => {
      setElapsedMs(baseMs + (Date.now() - syncedAt));
    }, 250);
    return () => window.clearInterval(id);
  }, [stateEvent.state, stateEvent.elapsed_ms, mockActive]);

  const relabelLocal = useCallback(
    (seg: TranscriptSegment, newSpeaker: string) => {
      setSegments((prev) =>
        prev.map((item) =>
          item.start_ms === seg.start_ms &&
          item.end_ms === seg.end_ms &&
          item.text === seg.text
            ? { ...item, speaker: newSpeaker }
            : item,
        ),
      );
    },
    [],
  );

  const clear = useCallback(() => {
    setSegments([]);
    setPartial(null);
  }, []);

  return {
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
  };
}
