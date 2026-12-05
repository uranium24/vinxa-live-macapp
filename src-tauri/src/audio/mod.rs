//! Audio capture traits and implementations yielding source-tagged 16 kHz mono f32 chunks.
pub mod mic;
pub mod resample;
pub mod system;

pub use mic::{list_input_devices, AudioDeviceInfo, MicSource};
pub use system::SystemAudioSource;

use std::sync::mpsc::SyncSender;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Mic,
    Remote,
}

#[derive(Debug, Clone)]
pub struct TaggedAudioChunk {
    pub source: SourceKind,
    pub speaker: String,
    pub samples: Vec<f32>,
}

/// Abstraction over a live audio input source producing tagged 16 kHz mono f32 PCM chunks.
pub trait AudioSource: Send {
    fn source_kind(&self) -> SourceKind;
    fn speaker_label(&self) -> &str;
    fn start(&mut self, tx: SyncSender<TaggedAudioChunk>) -> Result<(), String>;
    fn stop(&mut self) -> Result<(), String>;
}
