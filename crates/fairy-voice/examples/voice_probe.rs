use std::{
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};

use fairy_voice::{Capture, Transcriber, default_audio};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    if let Some(model) = args.next() {
        if model == "--speaker" {
            let root = args.next().ok_or("Sertakan root proyek FAIRY.")?;
            let start = Instant::now();
            let first =
                fairy_voice::speak(Path::new(&root), "Halo, ini tes suara lokal FAIRY.", || {
                    false
                })?
                .ok_or("Speaker tidak menerima sampel di atas ambang sinyal.")?;
            println!(
                "first_output_ms={} playback_total_ms={}",
                first.as_millis(),
                start.elapsed().as_millis()
            );
            return Ok(());
        }
        let language = args.next().ok_or("Sertakan kode bahasa.")?;
        let mode = args.next();
        let threads = match mode.as_deref() {
            Some("--threads") => args.next().ok_or("Sertakan jumlah thread.")?.parse()?,
            _ => 4,
        };
        let repeat = args.next().as_deref() == Some("--repeat");
        let samples: Vec<f32> = match mode.as_deref() {
            Some("--mic") => {
                eprintln!("Rekam 5 detik. Silakan bicara.");
                let capture = Capture::start()?;
                std::thread::sleep(Duration::from_secs(5));
                capture.stop()?
            }
            None | Some("--threads") => {
                let mut pcm = Vec::new();
                io::stdin().take(480_001).read_to_end(&mut pcm)?;
                if pcm.len() % 2 != 0 || pcm.len() > 480_000 {
                    return Err("Input harus PCM mono i16 16 kHz, maksimal 15 detik.".into());
                }
                pcm.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
                    .collect()
            }
            _ => return Err("Argumen mode audio tidak dikenal.".into()),
        };
        let started = Instant::now();
        let transcriber = Transcriber::open(Path::new(&model))?;
        let load = started.elapsed();
        let text = transcriber.transcribe_with_threads(&samples, &language, threads)?;
        let inference = started.elapsed() - load;
        eprintln!(
            "audio_ms={} load_ms={} inference_ms={}",
            samples.len() / 16,
            load.as_millis(),
            inference.as_millis()
        );
        println!("{text}");
        if repeat {
            let warm = Instant::now();
            let repeated = transcriber.transcribe_with_threads(&samples, &language, threads)?;
            eprintln!("warm_inference_ms={}", warm.elapsed().as_millis());
            if text != repeated {
                return Err("Transkripsi ulang berubah dengan PCM dan model yang sama.".into());
            }
        }
    } else {
        let (input, output) = default_audio()?;
        println!("Input: {input:?}\nOutput: {output:?}");
    }
    Ok(())
}
