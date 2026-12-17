use std::{env, process::ExitCode};

use fairy_core::SmokeRequest;
use fairy_inference::{ChatRequest, launch};

fn report(result: Result<(), impl std::fmt::Display>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

mod memory_migration;
mod observability;

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next(), args.next()) {
        (Some(command), None, None) if command == "nine-router-reconciliation-status" => {
            match fairy_inference::nine_router::reconciliation_status() {
                Ok(Some(request)) => {
                    println!(
                        "id={} started_unix_seconds={} model={}",
                        request.id,
                        request.started_unix_seconds,
                        fairy_inference::nine_router::FAIRY_MODEL
                    );
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    println!("Slot 9Router bersih.");
                    ExitCode::SUCCESS
                }
                Err(_) => {
                    eprintln!(
                        "Status 9Router belum dapat dibaca. Slot aktif, rusak, atau tidak tersedia."
                    );
                    ExitCode::FAILURE
                }
            }
        }
        (Some(command), Some(id), Some(confirmation))
            if command == "nine-router-reconcile" && confirmation == "--confirmed-terminal" =>
        {
            if args.next().is_some() {
                return ExitCode::from(2);
            }
            match id
                .to_str()
                .and_then(|id| fairy_inference::nine_router::confirm_gateway_outcome(id).ok())
            {
                Some(()) => {
                    println!(
                        "Slot 9Router dibuka setelah konfirmasi operator. Tugas lama tidak dikirim ulang."
                    );
                    ExitCode::SUCCESS
                }
                None => {
                    eprintln!(
                        "Konfirmasi ditolak. Pastikan slot idle dan ID sesuai catatan yang diperiksa."
                    );
                    ExitCode::FAILURE
                }
            }
        }
        #[cfg(windows)]
        (Some(command), Some(approval), None)
            if command == "engine-install-staged" && approval == "--approve-b13335" =>
        {
            report(fairy_inference::install_staged_pinned_package().map(|()| {
                println!("Paket b13335 terpasang di engines/llama.cpp/b13335.");
            }))
        }
        #[cfg(windows)]
        (Some(command), Some(approval), None)
            if command == "engine-stage-offline" && approval == "--approve-b13335" =>
        {
            report(fairy_inference::stage_offline_pinned_package().map(|()| {
                println!("Paket b13335 lolos verifikasi dan tersedia di engines/.staging/b13335.");
            }))
        }
        #[cfg(windows)]
        (Some(command), None, None) if command == "engine-verify-pinned" => {
            report(fairy_inference::verify_pinned_package().and_then(|()| {
                let preview = fairy_inference::pinned_install_preview()?;
                println!(
                    "{}: {} file, {} byte. SHA-256 cocok dengan baseline lokal.",
                    preview.version, preview.file_count, preview.extracted_bytes
                );
                Ok::<(), fairy_inference::InferenceError>(())
            }))
        }
        #[cfg(windows)]
        (Some(command), Some(approval), None)
            if command == "engine-register-pinned" && approval == "--approved" =>
        {
            report(fairy_inference::register_pinned_engine().map(|()| {
                println!("Paket llama.cpp dan GGUF terdaftar setelah verifikasi SHA-256 lokal.");
            }))
        }
        (Some(command), Some(text), None) if command == "smoke" => {
            let request = SmokeRequest {
                text: text.to_string_lossy().into_owned(),
            };
            println!("{}", request.run());
            ExitCode::SUCCESS
        }
        (Some(command), None, None) if command == "models" => {
            report((|| -> Result<(), fairy_inference::InferenceError> {
                let worker = launch()?;
                let models = worker.wait(worker.models()?)?;
                for model in models {
                    println!("{}", model.escape_debug());
                }
                Ok(())
            })())
        }
        (Some(command), None, None) if command == "llama-probe" => {
            report((|| -> Result<(), fairy_inference::InferenceError> {
                let worker = launch()?;
                let status = worker.wait(worker.probe_llama_cpp()?)?;
                println!("{status:?}");
                if status == fairy_inference::EngineReadiness::Ready {
                    for model in
                        worker.wait(worker.backend_models(fairy_inference::BackendId::LlamaCpp)?)?
                    {
                        println!("{}", model.escape_debug());
                    }
                }
                Ok(())
            })())
        }
        #[cfg(windows)]
        (Some(command), profile, None) if command == "llama-managed-smoke" => {
            use fairy_inference::{ManagedControl, ManagedProfile};
            let profile = match profile.as_deref().and_then(std::ffi::OsStr::to_str) {
                _ if profile.is_none() => ManagedProfile::Balanced,
                Some("gaming") => ManagedProfile::Gaming,
                Some("standby") => ManagedProfile::Standby,
                _ => {
                    eprintln!("Penggunaan: fairy-cli llama-managed-smoke [gaming|standby]");
                    return ExitCode::from(2);
                }
            };
            let control = ManagedControl::default();
            control.apply_profile(profile);
            report((|| -> Result<(), fairy_inference::InferenceError> {
                let worker = launch()?;
                let result = worker.wait(worker.managed_llama_chat(
                    ChatRequest {
                        prompt: "Berapa 25 persen dari 3500000? Jawab hanya dengan angka.".into(),
                        history: Vec::new(),
                        memory: Vec::new(),
                    },
                    control,
                )?)?;
                println!("{}", result.completion.text);
                println!("startup_ms={}", result.startup.as_millis());
                println!("http_ms={}", result.completion.request_time.as_millis());
                println!("release_ms={}", result.release.as_millis());
                println!("vram_before_mib={}", result.vram_before >> 20);
                if let Some(ready) = result.vram_ready {
                    println!("vram_ready_mib={}", ready >> 20);
                }
                println!("vram_after_mib={}", result.vram_after >> 20);
                Ok(())
            })())
        }
        #[cfg(windows)]
        (Some(command), Some(confirm), None)
            if command == "llama-confirm-stopped" && confirm == "--confirmed" =>
        {
            report(fairy_inference::reconcile_stopped_engine())
        }
        (Some(command), None, None) if command == "llama-smoke" => {
            report((|| -> Result<(), fairy_inference::InferenceError> {
                observability::ensure_chat_capacity()?;
                let worker = launch()?;
                let result = worker.wait(worker.llama_cpp_chat(ChatRequest {
                    prompt: "Berapa 25 persen dari 3500000? Jawab hanya dengan angka.".into(),
                    history: Vec::new(),
                    memory: Vec::new(),
                })?)?;
                println!("{}", result.text);
                println!("http_ms={}", result.request_time.as_millis());
                Ok(())
            })())
        }
        (Some(command), Some(confirm), None)
            if command == "memory-migrate-legacy" && confirm == "--approved" =>
        {
            report(memory_migration::run())
        }
        (Some(command), None, None) if command == "memory-verify-backup" => {
            report(memory_migration::verify_backup())
        }
        (Some(command), Some(text), None) if command == "local" => {
            report((|| -> Result<(), fairy_platform::ToolError> {
                let input = text.to_string_lossy();
                let tool = fairy_platform::parse(&input)?
                    .ok_or(fairy_platform::ToolError::InvalidCommand)?;
                match fairy_platform::run(tool)? {
                    fairy_platform::Outcome::Output(text) => {
                        println!("{text}");
                        Ok(())
                    }
                    fairy_platform::Outcome::Approval(_) => {
                        Err(fairy_platform::ToolError::NeedsApproval)
                    }
                }
            })())
        }
        (Some(command), Some(text), None) if command == "chat" => {
            report((|| -> Result<(), fairy_inference::InferenceError> {
                observability::ensure_chat_capacity()?;
                let worker = launch()?;
                let request = ChatRequest {
                    prompt: text.to_string_lossy().into_owned(),
                    history: Vec::new(),
                    memory: Vec::new(),
                };
                let result = worker.wait(worker.chat(request)?)?;
                println!("{}", result.text);
                if result.truncated {
                    eprintln!("Jawaban mencapai batas keluaran.");
                }
                Ok(())
            })())
        }
        (Some(command), None, None) if command == "chat-metrics" => {
            report(observability::run(false))
        }
        (Some(command), Some(profile), None) if command == "chat-metrics" && profile == "--v3" => {
            report(observability::run(true))
        }
        (Some(command), Some(confirmation), None)
            if command == "lu-confirm-idle" && confirmation == "--confirmed" =>
        {
            report(fairy_inference::confirm_lu_idle().map(|()| {
                println!(
                    "Slot lokal tersedia. Buka ulang FAIRY jika sesi sebelumnya masih terkunci."
                )
            }))
        }
        _ => {
            eprintln!(
                "Penggunaan: fairy-cli models | chat <teks> | chat-metrics [--v3] | llama-probe | llama-smoke | llama-managed-smoke | llama-confirm-stopped --confirmed | lu-confirm-idle --confirmed | local <perintah> | smoke <teks> | memory-verify-backup | memory-migrate-legacy --approved"
            );
            ExitCode::from(2)
        }
    }
}
