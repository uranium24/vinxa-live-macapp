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

export type TranscriptionStateName = "idle" | "loading" | "listening" | "error";

export interface TranscriptionStatusPayload {
  state: TranscriptionStateName;
  message: string | null;
}

export interface AppSettings {
  language: string;
  deviceName: string;
}
