//! Shared data contracts for audio, transcription, and encrypted storage.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioChunk {
    pub system_audio: Vec<f32>, // 16 kHz mono
    pub mic_audio: Vec<f32>,    // 16 kHz mono
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub speaker: String,
    pub language: Option<String>,
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: i64,
    pub title: String,
    pub started_at: i64,
    pub duration_sec: i64,
    pub summary: Option<String>,
}
