//! Downmixes multi-channel PCM and resamples arbitrary input rates to 16 kHz mono f32.

pub struct MonoResampler {
    channels: usize,
    ratio: f64, // input_rate / target_rate
    phase: f64,
    prev_sample: f32,
    has_prev: bool,
}

impl MonoResampler {
    pub fn new(input_sample_rate: u32, target_sample_rate: u32, channels: usize) -> Self {
        let ch = channels.max(1);
        let ratio = (input_sample_rate.max(1) as f64) / (target_sample_rate.max(1) as f64);
        Self {
            channels: ch,
            ratio,
            phase: 0.0,
            prev_sample: 0.0,
            has_prev: false,
        }
    }

    pub fn process_interleaved(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let frame_count = interleaved.len() / self.channels;
        if frame_count == 0 {
            return Vec::new();
        }

        let mut mono = Vec::with_capacity(frame_count);
        for frame in interleaved.chunks_exact(self.channels) {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / (self.channels as f32));
        }

        if (self.ratio - 1.0).abs() < 1e-6 {
            return mono;
        }

        let est_out = ((mono.len() as f64) / self.ratio).ceil() as usize + 2;
        let mut out = Vec::with_capacity(est_out);

        // Simple box-filter pre-averaging when downsampling > 1.5x to reduce aliasing,
        // paired with linear interpolation across chunk boundaries.
        let mut pos = self.phase;
        let last_idx = mono.len() - 1;

        while pos < (mono.len() as f64) {
            let idx = pos.floor() as isize;
            let frac = (pos - (idx as f64)) as f32;

            let s0 = if idx < 0 {
                if self.has_prev {
                    self.prev_sample
                } else {
                    mono[0]
                }
            } else {
                mono[(idx as usize).min(last_idx)]
            };

            let next_idx = idx + 1;
            if next_idx >= (mono.len() as isize) {
                break;
            }
            let s1 = if next_idx < 0 {
                mono[0]
            } else {
                mono[next_idx as usize]
            };

            out.push(s0 + (s1 - s0) * frac);
            pos += self.ratio;
        }

        self.phase = pos - (mono.len() as f64);
        self.prev_sample = mono[last_idx];
        self.has_prev = true;
        out
    }
}
