//! Input audio source backed by `cpal` (used for Mic and optional loopback devices like BlackHole).
use super::{resample::MonoResampler, AudioSource, SourceKind, TaggedAudioChunk, TARGET_SAMPLE_RATE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Sample, SampleFormat, StreamConfig};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok());

    let devices = host
        .input_devices()
        .map_err(|e| format!("Failed to enumerate audio input devices: {e}"))?;

    let mut result = Vec::new();
    for device in devices {
        if let Ok(name) = device.name() {
            let is_default = default_name.as_deref() == Some(name.as_str());
            result.push(AudioDeviceInfo { name, is_default });
        }
    }
    Ok(result)
}

pub struct MicSource {
    device_name: Option<String>,
    kind: SourceKind,
    speaker: String,
    stop_tx: Option<mpsc::Sender<()>>,
    thread_handle: Option<JoinHandle<()>>,
}

impl MicSource {
    pub fn new(
        device_name: Option<String>,
        kind: SourceKind,
        speaker: impl Into<String>,
    ) -> Self {
        Self {
            device_name,
            kind,
            speaker: speaker.into(),
            stop_tx: None,
            thread_handle: None,
        }
    }
}

fn find_input_device(requested_name: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    if let Some(target_name) = requested_name.filter(|s| !s.trim().is_empty()) {
        let devices = host
            .input_devices()
            .map_err(|e| format!("Could not query audio input devices: {e}"))?;
        for device in devices {
            if let Ok(name) = device.name() {
                if name == target_name {
                    return Ok(device);
                }
            }
        }
        return Err(format!(
            "Selected audio device '{target_name}' is not connected."
        ));
    }

    host.default_input_device().ok_or_else(|| {
        "No microphone input device found. Connect a microphone or check macOS Privacy & Security -> Microphone permissions.".to_string()
    })
}

fn friendly_audio_error(context: &str, err: impl std::fmt::Display) -> String {
    let msg = err.to_string();
    let lower = msg.to_lowercase();
    if lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("not authorized")
        || lower.contains("-66748")
    {
        return format!(
            "Microphone permission denied ({msg}). Allow access in System Settings -> Privacy & Security -> Microphone (during `npm run tauri dev`, grant permission to your Terminal or IDE)."
        );
    }
    if lower.contains("busy") || lower.contains("in use") || lower.contains("device unavailable") {
        return format!("Audio input device is busy or unavailable: {msg}");
    }
    format!("{context}: {msg}")
}

fn build_and_run_stream(
    device: &Device,
    kind: SourceKind,
    speaker: String,
    tx: SyncSender<TaggedAudioChunk>,
    ready_tx: mpsc::Sender<Result<(), String>>,
    stop_rx: mpsc::Receiver<()>,
) {
    let supported = match device.default_input_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            let _ = ready_tx.send(Err(friendly_audio_error(
                "Could not read audio input format (check permissions or device availability)",
                err,
            )));
            return;
        }
    };

    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate.0;

    let mut resampler = MonoResampler::new(sample_rate, TARGET_SAMPLE_RATE, channels);

    let err_fn = |err| {
        eprintln!("Audio input stream error: {err}");
    };

    let speaker_f32 = speaker.clone();
    let speaker_i16 = speaker.clone();
    let speaker_u16 = speaker;

    let stream_res = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| {
                let pcm = resampler.process_interleaved(data);
                if !pcm.is_empty() {
                    let _ = tx.try_send(TaggedAudioChunk {
                        source: kind,
                        speaker: speaker_f32.clone(),
                        samples: pcm,
                    });
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                let f32_buf: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                let pcm = resampler.process_interleaved(&f32_buf);
                if !pcm.is_empty() {
                    let _ = tx.try_send(TaggedAudioChunk {
                        source: kind,
                        speaker: speaker_i16.clone(),
                        samples: pcm,
                    });
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                let f32_buf: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                let pcm = resampler.process_interleaved(&f32_buf);
                if !pcm.is_empty() {
                    let _ = tx.try_send(TaggedAudioChunk {
                        source: kind,
                        speaker: speaker_u16.clone(),
                        samples: pcm,
                    });
                }
            },
            err_fn,
            None,
        ),
        other => {
            let _ = ready_tx.send(Err(format!(
                "Unsupported audio sample format: {other:?}"
            )));
            return;
        }
    };

    let stream = match stream_res {
        Ok(s) => s,
        Err(err) => {
            let _ = ready_tx.send(Err(friendly_audio_error(
                "Failed to open audio input stream",
                err,
            )));
            return;
        }
    };

    if let Err(err) = stream.play() {
        let _ = ready_tx.send(Err(friendly_audio_error(
            "Failed to start audio capture",
            err,
        )));
        return;
    }

    let _ = ready_tx.send(Ok(()));
    let _ = stop_rx.recv();
    drop(stream);
}

impl AudioSource for MicSource {
    fn source_kind(&self) -> SourceKind {
        self.kind
    }

    fn speaker_label(&self) -> &str {
        &self.speaker
    }

    fn start(&mut self, tx: SyncSender<TaggedAudioChunk>) -> Result<(), String> {
        let device = find_input_device(self.device_name.as_deref())?;
        let (stop_tx, stop_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let kind = self.kind;
        let speaker = self.speaker.clone();

        let thread_name = match kind {
            SourceKind::Mic => "vinxa-mic-capture",
            SourceKind::Remote => "vinxa-remote-capture",
        };

        let handle = std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                build_and_run_stream(&device, kind, speaker, tx, ready_tx, stop_rx);
            })
            .map_err(|e| format!("Failed to spawn audio thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => {
                self.stop_tx = Some(stop_tx);
                self.thread_handle = Some(handle);
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("Audio thread exited unexpectedly before starting.".to_string())
            }
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
        Ok(())
    }
}
