export interface TranscriptSegment {
  speaker: string;
  language: string | null;
  text: string;
  start_ms: number;
  end_ms: number;
}

export interface Session {
  id: number;
  title: string;
  started_at: number;
  duration_sec: number;
  summary: string | null;
}

export interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
}

export type ModelStateName = "missing" | "loading" | "ready" | "error";

export interface ModelStatus {
  status: ModelStateName;
  available: boolean;
  path: string | null;
  file_size_bytes: number | null;
  format: string | null;
  message: string | null;
}

export type TranscriptionPhaseName =
  | "idle"
  | "loading"
  | "listening"
  | "paused"
  | "stopping";

export interface TranscriptionStateEvent {
  state: TranscriptionPhaseName;
  session_id: number | null;
  elapsed_ms: number;
  has_remote: boolean;
  message: string | null;
}

export interface SegmentRelabeledEvent {
  session_id: number;
  start_ms: number;
  end_ms: number;
  text: string;
  speaker: string;
}

export interface ShortcutStatus {
  id: string;
  label: string;
  shortcut: string;
  display: string;
  registered: boolean;
  error: string | null;
}

export interface AppSettings {
  language: string;
  deviceName: string;
  remoteDeviceName: string;
  remoteLabel: string;
}
