use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use fairy_core::{Admission, ResourceGovernor, ResourceSample, WorkClass};
use fairy_inference::{ChatRequest, InferenceError, launch, model_id};
use std::path::PathBuf;

#[derive(Default)]
struct ResourceSamples {
    count: usize,
    min_available_ram_bytes: Option<u64>,
    peak_dedicated_vram_bytes: Option<u64>,
    peak_system_cpu_percent: Option<f32>,
}

pub(super) fn run(benchmark_profile: bool) -> Result<(), InferenceError> {
    let worker = launch()?;
    let root = ensure_chat_capacity()?;
    let started = Instant::now();
    let (stop, signal) = mpsc::channel::<()>();
    let sampler = thread::Builder::new()
        .name("fairy-metrics".into())
        .spawn(move || {
            let mut samples = ResourceSamples::default();
            loop {
                let sample = fairy_platform::system_status(&root);
                samples.count += 1;
                if let Some(ram) = sample.memory_available_bytes {
                    samples.min_available_ram_bytes = Some(
                        samples
                            .min_available_ram_bytes
                            .map_or(ram, |current| current.min(ram)),
                    );
                }
                if let Some(vram) = sample.gpu_memory_used_bytes {
                    samples.peak_dedicated_vram_bytes = Some(
                        samples
                            .peak_dedicated_vram_bytes
                            .map_or(vram, |current| current.max(vram)),
                    );
                }
                if let Some(cpu) = sample.cpu_percent {
                    samples.peak_system_cpu_percent = Some(
                        samples
                            .peak_system_cpu_percent
                            .map_or(cpu, |current| current.max(cpu)),
                    );
                }
                if signal.recv_timeout(Duration::from_millis(1800))
                    != Err(RecvTimeoutError::Timeout)
                {
                    return samples;
                }
            }
        })
        .map_err(|_| InferenceError::Worker)?;
    let request = ChatRequest {
        prompt: "Sebutkan dua warna dasar secara singkat.".into(),
        history: Vec::new(),
        memory: Vec::new(),
    };
    let result = if benchmark_profile {
        worker.benchmark_chat(request)
    } else {
        worker.chat(request)
    }
    .and_then(|task| worker.wait(task));
    let total = started.elapsed();
    drop(stop);
    let samples = sampler.join().map_err(|_| InferenceError::Worker)?;

    println!("model={}", model_id());
    println!("total_ms={}", total.as_millis());
    println!("samples={}", samples.count);
    println!(
        "min_available_ram_bytes={}",
        value(samples.min_available_ram_bytes)
    );
    println!(
        "peak_dedicated_vram_bytes={}",
        value(samples.peak_dedicated_vram_bytes)
    );
    println!(
        "peak_system_cpu_percent={}",
        value(samples.peak_system_cpu_percent)
    );
    println!("ttft_ms=unknown");
    println!("peak_shared_vram_bytes=unknown");
    let reply = result?;
    println!("lu_http_ms={}", reply.request_time.as_millis());
    println!("prompt_tokens={}", value(reply.prompt_tokens));
    println!("completion_tokens={}", value(reply.completion_tokens));
    let throughput = reply.completion_tokens.and_then(|tokens| {
        (!reply.request_time.is_zero())
            .then(|| format!("{:.2}", tokens as f64 / reply.request_time.as_secs_f64()))
    });
    println!("completion_tokens_per_http_second={}", value(throughput));
    println!("truncated={}", reply.truncated);
    Ok(())
}

pub(super) fn ensure_chat_capacity() -> Result<PathBuf, InferenceError> {
    let workspace = fairy_platform::workspace_root().map_err(|_| InferenceError::Worker)?;
    let root = workspace.parent().ok_or(InferenceError::Worker)?.to_owned();
    let metrics = fairy_platform::system_status(&root);
    let mut governor = ResourceGovernor::default();
    governor.sample(
        Duration::ZERO,
        ResourceSample {
            ram_available_bytes: metrics.memory_available_bytes,
            dedicated_vram_free_bytes: metrics
                .gpu_memory_total_bytes
                .zip(metrics.gpu_memory_used_bytes)
                .and_then(|(total, used)| total.checked_sub(used)),
            disk_available_bytes: metrics.disk_available_bytes,
            oom: false,
        },
    );
    if governor.decision(WorkClass::Heavy).admission != Admission::Allow {
        return Err(InferenceError::ResourcePressure);
    }
    Ok(root)
}

fn value<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |value| value.to_string())
}
