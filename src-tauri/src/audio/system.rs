//! Stub for teammate-owned ScreenCaptureKit system audio capture.
use super::{AudioSource, SourceKind, TaggedAudioChunk};
use std::sync::mpsc::SyncSender;

/// Placeholder for system/meeting audio capture via macOS ScreenCaptureKit.
///
/// TODO(teammate): Implement ScreenCaptureKit stream capture here, downmix and
/// resample to 16 kHz mono f32 PCM using `MonoResampler`, and push
/// `TaggedAudioChunk { source: SourceKind::Remote, speaker: self.speaker.clone(), samples }`
/// into `tx`. This plugs directly into the same Whisper worker pipeline as the
/// BlackHole loopback stopgap without modifying transcription or storage.
pub struct SystemAudioSource {
    speaker: String,
}

impl SystemAudioSource {
    pub fn new(speaker: impl Into<String>) -> Self {
        Self {
            speaker: speaker.into(),
        }
    }
}

impl Default for SystemAudioSource {
    fn default() -> Self {
        Self::new("Remote")
    }
}

impl AudioSource for SystemAudioSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::Remote
    }

    fn speaker_label(&self) -> &str {
        &self.speaker
    }

    fn start(&mut self, _tx: SyncSender<TaggedAudioChunk>) -> Result<(), String> {
        Err(
            "SystemAudioSource is not implemented yet (ScreenCaptureKit is owned by a teammate)."
                .to_string(),
        )
    }

    fn stop(&mut self) -> Result<(), String> {
        Ok(())
    }
}
