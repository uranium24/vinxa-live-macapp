//! Stub for teammate-owned ScreenCaptureKit system audio capture.
use super::AudioSource;
use std::sync::mpsc::SyncSender;

/// Placeholder for system/meeting audio capture via macOS ScreenCaptureKit.
///
/// TODO(teammate): Implement ScreenCaptureKit stream capture here, downmix and
/// resample to 16 kHz mono f32 PCM, and push chunks into `tx`.
pub struct SystemAudioSource;

impl SystemAudioSource {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SystemAudioSource {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSource for SystemAudioSource {
    fn name(&self) -> &str {
        "Remote"
    }

    fn start(&mut self, _tx: SyncSender<Vec<f32>>) -> Result<(), String> {
        Err(
            "SystemAudioSource is not implemented yet (ScreenCaptureKit is owned by a teammate)."
                .to_string(),
        )
    }

    fn stop(&mut self) -> Result<(), String> {
        Ok(())
    }
}
