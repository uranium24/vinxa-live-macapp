//! Audio capture traits and implementations yielding 16 kHz mono f32 chunks.
pub mod mic;
pub mod resample;
pub mod system;

pub use mic::{list_input_devices, AudioDeviceInfo, MicSource};
pub use system::SystemAudioSource;

use std::sync::mpsc::SyncSender;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Abstraction over a live audio input source producing 16 kHz mono f32 PCM chunks.
pub trait AudioSource: Send {
    fn name(&self) -> &str;
    fn start(&mut self, tx: SyncSender<Vec<f32>>) -> Result<(), String>;
    fn stop(&mut self) -> Result<(), String>;
}
