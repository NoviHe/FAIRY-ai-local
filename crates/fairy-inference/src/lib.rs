#[cfg(windows)]
mod engine_profile;
#[cfg(windows)]
mod model_catalog;
#[cfg(windows)]
pub use model_catalog::{
    ModelCandidate, ModelCompatibility, ModelSelection, model_candidates, verify_model_selection,
};
#[cfg(windows)]
mod engine_registry;
#[cfg(windows)]
pub use engine_profile::{KnownGoodProfile, load_engine_preferences, save_engine_preferences};
#[cfg(windows)]
pub use engine_registry::install_staged_pinned_package;
#[cfg(windows)]
pub use engine_registry::{InstalledVersion, VersionState};
mod llama_cpp;
mod lu;
mod openai;
#[cfg(windows)]
mod owned_engine;

#[cfg(windows)]
pub use engine_registry::{
    RegistrationStatus, pinned_install_preview, register_pinned_engine,
    stage_offline_pinned_package, verify_pinned_package,
};

#[cfg(windows)]
pub use owned_engine::{EngineReadyReply, WarmSession};

#[cfg(windows)]
pub use owned_engine::{
    ContextProfile, EngineInventory, EngineVersion, ManagedCompletion, ManagedControl,
    ManagedProfile, engine_inventory, reconcile_stopped_engine,
};

pub use lu::{LuWorker, claim_local_work, confirm_lu_idle, launch, model_id};

use std::{fmt, future::Future, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendId {
    Lu,
    LlamaCpp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineReadiness {
    Loading,
    Ready,
}

fn read_credential(path: &std::path::Path) -> Result<String, InferenceError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(4097).read_to_end(&mut bytes))
        .map_err(|_| InferenceError::Credential)?;
    if bytes.len() > 4096 {
        return Err(InferenceError::Credential);
    }
    std::str::from_utf8(&bytes)
        .map(|key| key.trim_start_matches('\u{feff}').trim().to_owned())
        .map_err(|_| InferenceError::Credential)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InferenceError {
    Credential,
    Authentication,
    Busy,
    InvalidInput,
    ModelUnavailable,
    Unreachable,
    Uncertain,
    Timeout,
    Protocol,
    EmptyResponse,
    Status(u16),
    Worker,
    ResourcePressure,
    InsufficientVram(u64),
    EngineIntegrity,
    InstallTargetExists,
    ManagedEnginePaused,
}

impl fmt::Display for InferenceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Credential => "Periksa kredensial backend lokal di folder api.",
            Self::Authentication => "Backend lokal menolak autentikasi.",
            Self::Busy => "Slot kerja lokal masih dipakai.",
            Self::InvalidInput => "Teks kosong atau melebihi batas.",
            Self::ModelUnavailable => "Model lokal FAIRY tidak tersedia.",
            Self::Unreachable => "Backend lokal tidak dapat dihubungi.",
            Self::Uncertain => {
                "Status pemrosesan backend lokal belum diketahui. Pastikan engine idle sebelum membuka slot kembali."
            }
            Self::Timeout => "Backend lokal tidak merespons sebelum batas waktu.",
            Self::Protocol => "Respons backend lokal tidak sesuai format.",
            Self::EmptyResponse => "Backend lokal tidak mengembalikan teks akhir.",
            Self::Status(code) => return write!(out, "Backend lokal mengembalikan HTTP {code}."),
            Self::Worker => "Worker inferensi lokal gagal dijalankan.",
            Self::ResourcePressure => "Resource Windows belum cukup untuk memulai chat lokal.",
            Self::InstallTargetExists => "Folder versi engine sudah ada. Pemasangan dibatalkan.",
            Self::InsufficientVram(free) => {
                return write!(
                    out,
                    "VRAM bebas {free} MiB. Chat lokal perlu minimal 3968 MiB."
                );
            }
            Self::EngineIntegrity => {
                "File engine, model, atau registry tidak cocok dengan paket terverifikasi."
            }
            Self::ManagedEnginePaused => "Gaming atau Standby menahan inferensi terkelola.",
        };
        out.write_str(message)
    }
}

impl std::error::Error for InferenceError {}

#[derive(Clone)]
pub struct ChatTurn {
    pub user: String,
    pub assistant: String,
}

pub struct ChatRequest {
    pub prompt: String,
    pub history: Vec<ChatTurn>,
    /// Saved notes explicitly selected and previewed by the user for this request.
    pub memory: Vec<String>,
}

pub struct Completion {
    pub text: String,
    pub truncated: bool,
    pub request_time: Duration,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
}

pub trait LocalInference {
    fn list_models(&self) -> impl Future<Output = Result<Vec<String>, InferenceError>> + Send;

    fn complete<'a>(
        &'a self,
        model: &'a str,
        request: ChatRequest,
    ) -> impl Future<Output = Result<Completion, InferenceError>> + Send + 'a;
}

pub const MAX_PROMPT_BYTES: usize = 1_600;
pub const MAX_MEMORY_BYTES: usize = 450;
pub const MAX_MEMORY_SNIPPETS: usize = 4;
pub mod agy_output;
pub mod codex_output;
pub mod nine_router;
