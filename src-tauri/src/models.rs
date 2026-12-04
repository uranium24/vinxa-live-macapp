use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioChunk {
    pub system_audio: Vec<f32>,   // 16 kHz mono
    pub mic_audio: Vec<f32>,      // 16 kHz mono
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub speaker: String,          // "Speaker 1", "Speaker 2"
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}