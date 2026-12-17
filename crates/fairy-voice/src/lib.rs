use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cpal::{
    SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

mod playback;
pub use playback::speak;

const WHISPER_RATE: u32 = 16_000;
const MAX_SECONDS: usize = 15;

pub struct Capture {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    fault: Arc<AtomicBool>,
    rate: u32,
}

pub const CAPTURE_LIMIT: Duration = Duration::from_secs(MAX_SECONDS as u64);
pub const PREFERRED_INPUT: &str = "Microphone (MH650)";

#[derive(Clone)]
pub struct Microphone {
    pub name: String,
    id: cpal::DeviceId,
}

pub fn microphones() -> Result<Vec<Microphone>, cpal::Error> {
    cpal::default_host()
        .input_devices()?
        .map(|device| {
            Ok(Microphone {
                name: device.description()?.name().to_owned(),
                id: device.id()?,
            })
        })
        .collect()
}

#[derive(Clone, Default)]
pub enum MicrophoneChoice {
    #[default]
    Preferred,
    WindowsDefault,
    Device(Microphone),
}

impl Capture {
    /// Call after explicit user initiation, off the UI thread.
    pub fn start() -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_with(&MicrophoneChoice::WindowsDefault)
    }

    pub fn start_with(choice: &MicrophoneChoice) -> Result<Self, Box<dyn std::error::Error>> {
        let host = cpal::default_host();
        let device = match choice {
            MicrophoneChoice::Preferred => host
                .input_devices()?
                .find(|device| {
                    device
                        .description()
                        .is_ok_and(|info| info.name() == PREFERRED_INPUT)
                })
                .or_else(|| host.default_input_device()),
            MicrophoneChoice::WindowsDefault => host.default_input_device(),
            MicrophoneChoice::Device(selected) => host
                .input_devices()?
                .find(|device| device.id().is_ok_and(|id| id == selected.id)),
        }
        .ok_or("Mikrofon pilihan tidak tersedia. Pilih perangkat lain.")?;
        let supported = device.default_input_config()?;
        let config = supported.config();
        let rate = config.sample_rate;
        if !(8_000..=192_000).contains(&rate) || config.channels == 0 {
            return Err("Format perangkat input audio tidak didukung.".into());
        }
        let limit = rate as usize * MAX_SECONDS;
        let samples = Arc::new(Mutex::new(Vec::with_capacity(limit)));
        let fault = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => {
                input_stream::<f32>(&device, config, &samples, &fault, limit)
            }
            cpal::SampleFormat::I16 => {
                input_stream::<i16>(&device, config, &samples, &fault, limit)
            }
            cpal::SampleFormat::U16 => {
                input_stream::<u16>(&device, config, &samples, &fault, limit)
            }
            _ => return Err("Format sampel perangkat input tidak didukung.".into()),
        }?;
        stream.play()?;
        Ok(Self {
            stream,
            samples,
            fault,
            rate,
        })
    }

    pub fn stop(self) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
        drop(self.stream);
        if self.fault.load(Ordering::Relaxed) {
            return Err("Perangkat input audio terputus.".into());
        }
        let samples = self.samples.lock().map_err(|_| "Buffer audio gagal.")?;
        Ok(resample_for_whisper(&samples, self.rate))
    }

    pub fn trailing_silence(&self) -> bool {
        let Ok(samples) = self.samples.try_lock() else {
            return false;
        };
        let window = self.rate as usize / 50;
        let tail = window * 35;
        if samples.len() < tail + window {
            return false;
        }
        let (earlier, recent) = samples.split_at(samples.len() - tail);
        earlier.chunks_exact(window).any(is_voiced) && !recent.chunks_exact(window).any(is_voiced)
    }
}

fn is_voiced(samples: &[f32]) -> bool {
    samples.iter().map(|sample| sample * sample).sum::<f32>() > samples.len() as f32 * 0.000064
}

pub fn has_speech_energy(samples: &[f32]) -> bool {
    samples
        .as_chunks::<320>()
        .0
        .iter()
        .any(|frame| is_voiced(frame))
}

fn input_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    samples: &Arc<Mutex<Vec<f32>>>,
    fault: &Arc<AtomicBool>,
    limit: usize,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = usize::from(config.channels);
    let samples = Arc::clone(samples);
    let fault = Arc::clone(fault);
    device.build_input_stream(
        config,
        move |frames: &[T], _| {
            if let Ok(mut samples) = samples.try_lock() {
                let remaining = limit - samples.len();
                samples.extend(frames.chunks_exact(channels).take(remaining).map(|frame| {
                    let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
                    (sum / channels as f32).clamp(-1.0, 1.0)
                }));
            }
        },
        move |error| {
            // WASAPI can recover after a packet discontinuity.
            if error.kind() != cpal::ErrorKind::Xrun {
                fault.store(true, Ordering::Relaxed);
            }
        },
        Some(Duration::from_secs(2)),
    )
}

fn resample_for_whisper(samples: &[f32], rate: u32) -> Vec<f32> {
    let output_len = samples.len() * WHISPER_RATE as usize / rate as usize;
    (0..output_len)
        .map(|i| {
            let start = i * rate as usize / WHISPER_RATE as usize;
            let end = ((i + 1) * rate as usize / WHISPER_RATE as usize).max(start + 1);
            let window = &samples[start..end];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect()
}

pub fn default_audio()
-> Result<(cpal::SupportedStreamConfig, cpal::SupportedStreamConfig), cpal::Error> {
    let host = cpal::default_host();
    let input = host
        .default_input_device()
        .ok_or(cpal::ErrorKind::DeviceNotAvailable)?;
    let output = host
        .default_output_device()
        .ok_or(cpal::ErrorKind::DeviceNotAvailable)?;
    Ok((
        input.default_input_config()?,
        output.default_output_config()?,
    ))
}

pub struct Transcriber(WhisperContext);

impl Transcriber {
    pub fn open(model: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut config = WhisperContextParameters::default();
        config.use_gpu(false);
        let model = model.to_str().ok_or("Path model bukan UTF-8.")?;
        Ok(Self(WhisperContext::new_with_params(model, config)?))
    }

    /// Accepts mono f32 PCM sampled at 16 kHz. Audio is never written by this adapter.
    pub fn transcribe(
        &self,
        samples: &[f32],
        language: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        self.transcribe_with_threads(samples, language, 4)
    }

    pub fn transcribe_with_threads(
        &self,
        samples: &[f32],
        language: &str,
        threads: i32,
    ) -> Result<String, Box<dyn std::error::Error>> {
        if !matches!(threads, 2 | 4) {
            return Err("Whisper mendukung pilihan 2 atau 4 thread FAIRY.".into());
        }
        if samples.is_empty()
            || samples.len() > 240_000
            || samples
                .iter()
                .any(|sample| !sample.is_finite() || sample.abs() > 1.0)
        {
            return Err("PCM harus valid dan berdurasi maksimal 15 detik.".into());
        }
        let mut state = self.0.create_state()?;
        let mut config = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        config.set_language(Some(language));
        config.set_n_threads(threads);
        config.set_print_progress(false);
        config.set_print_realtime(false);
        config.set_print_timestamps(false);
        config.set_print_special(false);
        config.set_no_context(true);
        state.full(config, samples)?;
        let mut text = String::new();
        for segment in state.as_iter() {
            text.push_str(segment.to_str()?);
        }
        if text.trim().is_empty() {
            return Err("Whisper tidak mengembalikan transkrip.".into());
        }
        Ok(text.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_capture_rate_and_averages_downsample_windows() {
        assert_eq!(
            resample_for_whisper(&[0.0, 0.5, 1.0, 1.0, 0.5, 0.0], 48_000),
            [0.5, 0.5]
        );
        assert_eq!(
            resample_for_whisper(&[0.25, 0.5], 8_000),
            [0.25, 0.25, 0.5, 0.5]
        );
        assert!(resample_for_whisper(&[], 48_000).is_empty());
    }
}
