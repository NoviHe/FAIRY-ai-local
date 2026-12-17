use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use cpal::{
    FromSample, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

const MAX_WAV: u64 = 2 * 1024 * 1024;

/// Synthesizes a bounded local utterance and sends PCM to the default output.
pub fn speak(
    root: &Path,
    text: &str,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Duration>, &'static str> {
    let requested = Instant::now();
    let text = text.trim();
    if text.is_empty() || text.len() > 500 || text.contains('\0') {
        return Err("Bacaan harus berisi paling banyak 500 byte teks.");
    }
    if cancelled() {
        return Ok(None);
    }
    let folder = root.join("cache").join("piper-native").join("bin");
    let voice = root
        .join("model")
        .join("piper")
        .join("id_ID-news_tts-medium.onnx");
    let mut command = Command::new(folder.join("piper_exe.exe"));
    command
        .current_dir(&folder)
        .env_clear()
        .arg("-m")
        .arg(voice)
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system_root);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|_| "Piper native tidak tersedia.")?;
    let mut input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        output
            .take(MAX_WAV + 1)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let written = writeln!(input, "{}", text.replace(['\n', '\r'], " "));
    drop(input);
    // Closing stdin signals Piper to finish its one utterance.
    let start = Instant::now();
    let status = loop {
        if cancelled() || written.is_err() || start.elapsed() >= Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("Sintesis Piper berhenti atau melewati batas waktu.");
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("Status Piper tidak tersedia.");
            }
        }
    };
    let data = reader
        .join()
        .map_err(|_| "Gagal membaca audio Piper.")?
        .map_err(|_| "Gagal membaca audio Piper.")?;
    if cancelled() {
        return Ok(None);
    }
    if !status?.success() || data.len() as u64 > MAX_WAV {
        return Err("Keluaran Piper tidak valid.");
    }
    let (rate, samples) = piper_pcm(&data)?;
    play(rate, &samples, requested, cancelled)
}

fn piper_pcm(wav: &[u8]) -> Result<(u32, Vec<f32>), &'static str> {
    let invalid = "Format WAV mono Piper tidak valid.";
    if wav.get(..4) != Some(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return Err(invalid);
    }
    let mut cursor = 12;
    let mut rate = None;
    while let Some(chunk) = wav.get(cursor..cursor + 8) {
        let length = u32::from_le_bytes(chunk[4..8].try_into().expect("chunk size")) as usize;
        let start = cursor + 8;
        if &chunk[..4] == b"fmt " {
            let format = wav
                .get(start..start + length)
                .filter(|f| f.len() >= 16)
                .ok_or(invalid)?;
            let float = format[..4] == [3, 0, 1, 0] && format[14..16] == [32, 0];
            if !float && (format[..4] != [1, 0, 1, 0] || format[14..16] != [16, 0]) {
                return Err(invalid);
            }
            let value = u32::from_le_bytes(format[4..8].try_into().expect("sample rate"));
            rate = Some((value, float)).filter(|(rate, _)| (8_000..=48_000).contains(rate));
        } else if &chunk[..4] == b"data" {
            // Piper stdout advertises an open-ended data chunk.
            let samples = &wav[start..start + length.min(wav.len() - start)];
            let (rate, float) = rate.ok_or(invalid)?;
            let pcm = if float {
                let (words, tail) = samples.as_chunks::<4>();
                if !tail.is_empty() {
                    return Err(invalid);
                }
                words
                    .iter()
                    .map(|word| f32::from_le_bytes(*word))
                    .collect::<Vec<_>>()
            } else {
                let (words, tail) = samples.as_chunks::<2>();
                if !tail.is_empty() {
                    return Err(invalid);
                }
                words
                    .iter()
                    .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
                    .collect()
            };
            if pcm.is_empty() || pcm.iter().any(|sample| !sample.is_finite()) {
                return Err(invalid);
            }
            return Ok((rate, pcm));
        }
        cursor = start + length + (length % 2);
    }
    Err(invalid)
}

fn play(
    rate: u32,
    samples: &[f32],
    requested: Instant,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Duration>, &'static str> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("Speaker tidak tersedia.")?;
    let supported = device
        .default_output_config()
        .map_err(|_| "Konfigurasi speaker gagal.")?;
    let config = supported.config();
    if config.channels == 0 || config.sample_rate == 0 {
        return Err("Format speaker tidak valid.");
    }
    let duration = Duration::from_secs_f64(samples.len() as f64 / f64::from(rate));
    let (send, receive) = mpsc::sync_channel(1);
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            stream::<f32>(&device, config, rate, samples.to_vec(), requested, send)
        }
        cpal::SampleFormat::I16 => {
            stream::<i16>(&device, config, rate, samples.to_vec(), requested, send)
        }
        cpal::SampleFormat::U16 => {
            stream::<u16>(&device, config, rate, samples.to_vec(), requested, send)
        }
        _ => return Err("Format sampel speaker tidak didukung."),
    }
    .map_err(|_| "Gagal membuka speaker.")?;
    stream.play().map_err(|_| "Gagal memulai playback.")?;
    let start = Instant::now();
    while !cancelled() && start.elapsed() <= duration + Duration::from_secs(3) {
        match receive.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if cancelled() {
        Ok(None)
    } else {
        Err("Playback melewati batas waktu.")
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    rate: u32,
    samples: Vec<f32>,
    requested: Instant,
    done: mpsc::SyncSender<Result<Option<Duration>, &'static str>>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let step = f64::from(rate) / f64::from(config.sample_rate);
    let mut position = 0.0;
    let mut first_output = None;
    let completed = done.clone();
    device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let already_drained = position >= samples.len() as f64;
            for frame in data.chunks_exact_mut(channels) {
                let i = position as usize;
                let value = samples.get(i).map_or(0.0, |sample| {
                    let next = samples.get(i + 1).unwrap_or(sample);
                    sample + (next - sample) * position.fract() as f32
                });
                if first_output.is_none() && value.abs() > 0.003 {
                    first_output = Some(requested.elapsed());
                }
                for (index, channel) in frame.iter_mut().enumerate() {
                    *channel = T::from_sample(if index < 2 { value } else { 0.0 });
                }
                position += step;
            }
            if already_drained {
                let _ = completed.try_send(Ok(first_output));
            }
        },
        move |_| {
            let _ = done.try_send(Err("Perangkat playback terputus."));
        },
        Some(Duration::from_secs(2)),
    )
}
