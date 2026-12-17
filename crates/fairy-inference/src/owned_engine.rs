use std::{
    fs::{self, File},
    net::Ipv4Addr,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use fairy_core::{Admission, ResourceGovernor, ResourceSample, WorkClass};
use tokio::sync::{mpsc, oneshot};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::{AF_INET, AF_INET6},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::CREATE_NO_WINDOW,
    },
};

use crate::{
    ChatRequest, Completion, EngineReadiness, InferenceError as Error, LocalInference,
    llama_cpp::LlamaCpp,
    lu::{lock_local_slot, project_root, require_idle_slot},
};

const PORT: u16 = 8080;
const GIB: u64 = 1024 * 1024 * 1024;
const OWNED_MARKER: u64 = 3;
const POLL: Duration = Duration::from_millis(750);
const DRAIN_GRACE: Duration = Duration::from_secs(10);
const WARM_IDLE: Duration = Duration::from_secs(300);
pub(crate) const ENGINE_VERSION: &str = "b13335";
pub(crate) const ENGINE_FILE: &str = "engines/llama.cpp/b13335/llama-server.exe";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineVersion {
    #[default]
    Baseline,
    Candidate,
}

impl EngineVersion {
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => ENGINE_VERSION,
            Self::Candidate => "b13359",
        }
    }
}
pub(crate) const MODEL_FILE: &str = "model/gguf/Huihui-Qwen3.5-4B-abliterated.Q5_K_M.gguf";

pub struct EngineInventory {
    pub pinned_version: &'static str,
    pub engine_present: bool,
    pub model_path: &'static str,
    pub model_bytes: Option<u64>,
    pub registration: crate::RegistrationStatus,
    pub install_available: bool,
    pub known_good: Result<Option<crate::KnownGoodProfile>, Error>,
    pub versions: Result<Vec<crate::InstalledVersion>, Error>,
}

/// Filesystem inventory only. Readiness and residency need separate evidence.
pub fn engine_inventory(root: &Path) -> EngineInventory {
    EngineInventory {
        pinned_version: ENGINE_VERSION,
        engine_present: project_file(root, ENGINE_FILE).is_ok(),
        model_path: MODEL_FILE,
        model_bytes: project_file(root, MODEL_FILE)
            .ok()
            .and_then(|path| fs::metadata(path).ok())
            .map(|metadata| metadata.len()),
        registration: crate::engine_registry::registration_status(root),
        install_available: crate::engine_registry::install_available(root),
        known_good: crate::engine_profile::read_known_good(root),
        versions: crate::engine_registry::installed_versions(root),
    }
}

pub(crate) type WarmTurn = (ChatRequest, oneshot::Sender<Result<Completion, Error>>);
pub type EngineReadyReply = oneshot::Receiver<Result<Duration, Error>>;

pub struct WarmSession {
    pub(crate) requests: mpsc::Sender<WarmTurn>,
    pub(crate) control: ManagedControl,
    pub(crate) task: tokio::task::JoinHandle<Result<(), Error>>,
    pub(crate) failure: Arc<OnceLock<Error>>,
}

impl WarmSession {
    pub fn is_closed(&self) -> bool {
        self.task.is_finished()
    }

    pub fn failure(&self) -> Option<Error> {
        self.failure.get().copied()
    }

    pub fn send(
        &self,
        request: ChatRequest,
    ) -> Result<oneshot::Receiver<Result<Completion, Error>>, Error> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .try_send((request, reply))
            .map_err(|_| Error::Busy)?;
        Ok(answer)
    }

    pub fn stop(&self) {
        self.control.apply_profile(ManagedProfile::Standby);
    }

    pub async fn finish(self) -> Result<(), Error> {
        self.stop();
        drop(self.requests);
        match self.task.await.map_err(|_| Error::Worker)? {
            Err(Error::ManagedEnginePaused) => Ok(()),
            result => result,
        }
    }

    pub fn finish_blocking(self) -> Result<(), Error> {
        self.stop();
        drop(self.requests);
        crate::launch()?.wait(self.task)
    }
}

fn context_for_vram(free_mib: u64) -> Result<&'static str, Error> {
    match free_mib {
        4096.. => Ok("4096"),
        // The benchmark measured 64 MiB less CUDA KV and 72 MiB less
        // peak dedicated usage. Keep the governor's critical floor active.
        3968.. => Ok("2048"),
        _ => Err(Error::InsufficientVram(free_mib)),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextProfile {
    #[default]
    Balanced,
    Pressure,
}

impl ContextProfile {
    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::Pressure => "Pressure",
        }
    }

    fn context(self, free_mib: u64) -> Result<&'static str, Error> {
        let available = context_for_vram(free_mib)?;
        Ok(match self {
            Self::Balanced => available,
            Self::Pressure => "2048",
        })
    }
}

#[derive(Clone, Copy)]
pub enum ManagedProfile {
    Balanced,
    Gaming,
    Standby,
}

/// Control for one session. Returning to Balanced requires a new session.
#[derive(Clone, Default)]
pub struct ManagedControl(
    Arc<AtomicBool>,
    ContextProfile,
    crate::ModelSelection,
    EngineVersion,
);

impl ManagedControl {
    pub(crate) fn with_preferences(
        profile: ContextProfile,
        model: crate::ModelSelection,
        version: EngineVersion,
    ) -> Self {
        Self(Arc::default(), profile, model, version)
    }
    pub fn apply_profile(&self, profile: ManagedProfile) {
        if matches!(profile, ManagedProfile::Gaming | ManagedProfile::Standby) {
            self.0.store(true, Ordering::Release);
        }
    }

    fn check(&self) -> Result<(), Error> {
        if self.0.load(Ordering::Acquire) {
            return Err(Error::ManagedEnginePaused);
        }
        Ok(())
    }
}

async fn drain_generation<T>(
    generation: impl Future<Output = Result<T, Error>>,
    poll: Duration,
    grace: Duration,
    mut should_drain: impl FnMut() -> Option<Error>,
) -> Result<T, Error> {
    let mut generation = std::pin::pin!(generation);
    let mut draining: Option<(tokio::time::Instant, Error)> = None;
    loop {
        let window = if let Some((deadline, reason)) = draining {
            let remaining = deadline - tokio::time::Instant::now();
            if remaining.is_zero() {
                return Err(reason);
            }
            poll.min(remaining)
        } else {
            poll
        };
        if let Ok(result) = tokio::time::timeout(window, &mut generation).await {
            return result;
        }
        if draining.is_none()
            && let Some(reason) = should_drain()
        {
            draining = Some((tokio::time::Instant::now() + grace, reason));
        }
    }
}

pub struct ManagedCompletion {
    pub completion: Completion,
    pub startup: Duration,
    pub release: Duration,
    pub vram_before: u64,
    pub vram_ready: Option<u64>,
    pub vram_after: u64,
}

fn record(file: &File, marker: u64) -> Result<(), Error> {
    file.set_len(marker)
        .and_then(|()| file.sync_all())
        .map_err(|_| Error::Uncertain)
}

pub(crate) fn project_file(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    let mut path = root.to_owned();
    for component in Path::new(relative).components() {
        path.push(component);
        use std::os::windows::fs::MetadataExt;
        if fs::symlink_metadata(&path)
            .map_err(|_| Error::ModelUnavailable)?
            .file_attributes()
            & 0x400
            != 0
        {
            return Err(Error::ModelUnavailable);
        }
    }
    if !path.is_file() {
        return Err(Error::ModelUnavailable);
    }
    Ok(path)
}

fn engine_process_present() -> Result<bool, Error> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(Error::Worker);
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut row = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut row) } == 0 {
        return Err(Error::Worker);
    }
    loop {
        let end = row
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(row.szExeFile.len());
        let name = String::from_utf16_lossy(&row.szExeFile[..end]).to_ascii_lowercase();
        if name.starts_with("llama-")
            || name.contains("locallyuncensored")
            || name.contains("locally-uncensored")
            || name.contains("locally uncensored")
            || matches!(
                name.as_str(),
                "ollama.exe" | "lm studio.exe" | "llmster.exe"
            )
        {
            return Ok(true);
        }
        if unsafe { Process32NextW(snapshot.as_raw_handle(), &mut row) } == 0 {
            return if std::io::Error::last_os_error().raw_os_error() == Some(18) {
                Ok(false)
            } else {
                Err(Error::Worker)
            };
        }
    }
}

fn tcp_rows<T: Copy>(family: u16) -> Result<Vec<T>, Error> {
    let mut bytes = 0;
    let query = |table, size| unsafe {
        GetExtendedTcpTable(
            table,
            size,
            0,
            u32::from(family),
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if query(std::ptr::null_mut(), &mut bytes) != ERROR_INSUFFICIENT_BUFFER {
        return Err(Error::Worker);
    }
    for _ in 0..3 {
        if bytes > 4 * 1024 * 1024 {
            return Err(Error::Worker);
        }
        let mut table = vec![0_u32; (bytes as usize).div_ceil(4)];
        match query(table.as_mut_ptr().cast(), &mut bytes) {
            ERROR_INSUFFICIENT_BUFFER => continue,
            0 => {
                let count = *table.first().ok_or(Error::Worker)? as usize;
                if count > (table.len() * 4 - 4) / size_of::<T>() {
                    return Err(Error::Worker);
                }
                // Both Windows owner-row tables place their first row after the DWORD count.
                let rows = table.as_ptr().wrapping_add(1).cast::<T>();
                return Ok((0..count)
                    .map(|i| unsafe { rows.add(i).read_unaligned() })
                    .collect());
            }
            _ => return Err(Error::Worker),
        }
    }
    Err(Error::Worker)
}

fn known_port(port: u32) -> bool {
    matches!(u16::from_be(port as u16), PORT | 8129 | 8127 | 11434 | 1234)
}

fn owned_listener(pid: Option<u32>) -> Result<bool, Error> {
    if tcp_rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)?
        .iter()
        .any(|row| known_port(row.dwLocalPort))
    {
        return Err(Error::Busy);
    }
    let mut found = false;
    for row in tcp_rows::<MIB_TCPROW_OWNER_PID>(AF_INET)? {
        if known_port(row.dwLocalPort) {
            if Some(row.dwOwningPid) != pid
                || u16::from_be(row.dwLocalPort as u16) != PORT
                || Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()) != Ipv4Addr::LOCALHOST
            {
                return Err(Error::Busy);
            }
            found = true;
        }
    }
    Ok(found)
}

fn require_no_engine() -> Result<(), Error> {
    owned_listener(None)?;
    if engine_process_present()? {
        return Err(Error::Busy);
    }
    Ok(())
}

/// The operator confirms residency is empty after an interrupted managed session.
pub fn reconcile_stopped_engine() -> Result<(), Error> {
    let slot = lock_local_slot(&project_root()?)?;
    if slot.metadata().map_err(|_| Error::Worker)?.len() != OWNED_MARKER {
        return Err(Error::Uncertain);
    }
    require_no_engine()?;
    record(&slot, 0)
}

struct OwnedEngine {
    child: Child,
    job: OwnedHandle,
}

impl OwnedEngine {
    fn spawn(mut command: Command) -> Result<Self, Error> {
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(Error::Worker);
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(Error::Worker);
        }
        let mut child = command.spawn().map_err(|_| Error::Worker)?;
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let _ = child.kill();
            // The persisted lease remains conservative if spawn/assignment fails.
            return Err(Error::Uncertain);
        }
        Ok(Self { child, job })
    }

    async fn stop(self) -> Result<(), Error> {
        let Self { mut child, job } = self;
        // The pinned server has no authenticated shutdown endpoint. Closing this
        // private job ends only the owned process tree after HTTP has drained.
        drop(job);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(15) {
            if child.try_wait().map_err(|_| Error::Uncertain)?.is_some() {
                return Ok(());
            }
            tokio::time::sleep(POLL).await;
        }
        Err(Error::Uncertain)
    }
}

fn observe(root: &Path, governor: &mut ResourceGovernor, start: Instant) -> ResourceSample {
    let status = fairy_platform::system_status(root);
    let sample = ResourceSample {
        ram_available_bytes: status.memory_available_bytes,
        dedicated_vram_free_bytes: status
            .gpu_memory_total_bytes
            .zip(status.gpu_memory_used_bytes)
            .and_then(|(total, used)| total.checked_sub(used)),
        disk_available_bytes: status.disk_available_bytes,
        oom: false,
    };
    governor.sample(start.elapsed(), sample);
    sample
}

pub(crate) async fn run(
    root: &Path,
    request: ChatRequest,
    control: ManagedControl,
) -> Result<ManagedCompletion, Error> {
    run_session(root, Some(request), control, None, &mut None, &mut None)
        .await?
        .ok_or(Error::Worker)
}

pub(crate) async fn run_warm(
    root: &Path,
    mut turns: mpsc::Receiver<WarmTurn>,
    control: ManagedControl,
    mut preload: Option<oneshot::Sender<Result<Duration, Error>>>,
) -> Result<(), Error> {
    let (request, mut reply) = if preload.is_some() {
        (None, None)
    } else {
        let Some((request, reply)) = turns.recv().await else {
            return Ok(());
        };
        (Some(request), Some(reply))
    };
    let result = run_session(
        root,
        request,
        control,
        Some(&mut turns),
        &mut reply,
        &mut preload,
    )
    .await;
    turns.close();
    let error = result.as_ref().err().copied().unwrap_or(Error::Worker);
    if let Some(reply) = reply {
        let _ = reply.send(Err(error));
    }
    if let Some(preload) = preload {
        let _ = preload.send(Err(error));
    }
    result.map(|_| ())
}

async fn run_session(
    root: &Path,
    mut request: Option<ChatRequest>,
    control: ManagedControl,
    mut turns: Option<&mut mpsc::Receiver<WarmTurn>>,
    reply: &mut Option<oneshot::Sender<Result<Completion, Error>>>,
    preload: &mut Option<oneshot::Sender<Result<Duration, Error>>>,
) -> Result<Option<ManagedCompletion>, Error> {
    control.check()?;
    let slot = require_idle_slot(lock_local_slot(root)?)?;
    require_no_engine()?;
    let executable = match control.3 {
        EngineVersion::Baseline => project_file(root, ENGINE_FILE)?,
        EngineVersion::Candidate => crate::engine_registry::verified_candidate(root)?,
    };
    let model = project_file(root, control.2.relative_path())?;
    let key = project_file(root, "api/llama-m1/key.txt")?;
    let backend = LlamaCpp::load(root)?;
    let system_root = std::env::var_os("SystemRoot").ok_or(Error::Worker)?;
    let cache_root = root.join("cache");
    let cuda_cache = cache_root.join("llama-cuda");
    use std::os::windows::fs::MetadataExt;
    let check_directory = |path: &Path| -> Result<(), Error> {
        let metadata = fs::symlink_metadata(path).map_err(|_| Error::Worker)?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::Worker);
        }
        Ok(())
    };
    check_directory(&cache_root)?;
    match fs::create_dir(&cuda_cache) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Worker),
    }
    check_directory(&cuda_cache)?;
    let mut command = Command::new(&executable);
    command
        .current_dir(executable.parent().ok_or(Error::Worker)?)
        .env_clear()
        .env("SystemRoot", system_root)
        .env("CUDA_CACHE_PATH", &cuda_cache)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-m")
        .arg(model)
        .arg("--api-key-file")
        .arg(key)
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            "8080",
            "-ngl",
            "auto",
            "-t",
            "6",
            "-np",
            "1",
            "-b",
            "256",
            "-ub",
            "128",
            "-fa",
            "auto",
            "--no-warmup",
            "--no-agent",
            "--no-webui",
            "--cors-origins",
            "localhost",
        ]);

    let mut governor = ResourceGovernor::new();
    let clock = Instant::now();
    let before = observe(root, &mut governor, clock);
    let vram_before = before
        .dedicated_vram_free_bytes
        .ok_or(Error::ResourcePressure)?;
    let effective_context = control.1.context(vram_before >> 20)?;
    command.args(["-c", effective_context]);
    if before
        .ram_available_bytes
        .is_none_or(|bytes| bytes < 7 * GIB / 2)
        || governor.decision(WorkClass::Heavy).admission != Admission::Allow
    {
        return Err(Error::ResourcePressure);
    }
    control.check()?;
    record(&slot, OWNED_MARKER)?;
    let mut engine = OwnedEngine::spawn(command).map_err(|_| Error::Uncertain)?;
    let operation = async {
        let pid = engine.child.id();
        loop {
            control.check()?;
            if engine
                .child
                .try_wait()
                .map_err(|_| Error::Worker)?
                .is_some()
            {
                return Err(Error::Unreachable);
            }
            if clock.elapsed() >= Duration::from_secs(165) {
                return Err(Error::Timeout);
            }
            observe(root, &mut governor, clock);
            if governor.decision(WorkClass::Heavy).admission == Admission::Reject {
                return Err(Error::ResourcePressure);
            }
            if owned_listener(Some(pid))? && backend.readiness().await? == EngineReadiness::Ready {
                break;
            }
            tokio::time::sleep(POLL).await;
        }
        let startup = clock.elapsed();
        let vram_ready = observe(root, &mut governor, clock).dedicated_vram_free_bytes;
        let id = backend.discover_model().await?;
        control.check()?;
        observe(root, &mut governor, clock);
        // Startup and generation belong to the same admitted turn. Warnings
        // defer new turns. A critical decision still aborts this one.
        if governor.decision(WorkClass::Heavy).admission == Admission::Reject {
            return Err(Error::ResourcePressure);
        }
        if let Some(preload) = preload.take() {
            let _ = preload.send(Ok(startup));
        }
        // After draining or disconnecting, the outer session still verifies exit
        // and VRAM release before admitting work again.
        let mut recorded_good = false;
        loop {
            if let Some(prompt) = request.take() {
                let completion = drain_generation(
                    backend.complete(&id, prompt),
                    Duration::from_secs(2),
                    DRAIN_GRACE,
                    || {
                        observe(root, &mut governor, clock);
                        control.check().err().or_else(|| {
                            (governor.decision(WorkClass::Heavy).admission == Admission::Reject)
                                .then_some(Error::ResourcePressure)
                        })
                    },
                )
                .await?;
                if control.3 == EngineVersion::Baseline && !recorded_good && !completion.truncated {
                    let effective_context =
                        effective_context.parse().map_err(|_| Error::Protocol)?;
                    recorded_good = crate::engine_profile::record_known_good(
                        root,
                        control.1,
                        effective_context,
                        control.2,
                    )
                    .is_ok();
                }
                if turns.is_none() {
                    return Ok(Some((startup, vram_ready, completion)));
                }
                if let Some(reply) = reply.take() {
                    let _ = reply.send(Ok(completion));
                }
            }
            let turns = turns.as_deref_mut().ok_or(Error::Worker)?;
            let idle = Instant::now();
            (request, *reply) = loop {
                if control.check().is_err() || idle.elapsed() >= WARM_IDLE {
                    return Ok(None);
                }
                observe(root, &mut governor, clock);
                if engine
                    .child
                    .try_wait()
                    .map_err(|_| Error::Worker)?
                    .is_some()
                {
                    return Err(Error::Unreachable);
                }
                if governor.decision(WorkClass::Heavy).admission == Admission::Reject {
                    return Ok(None);
                }
                let poll = Duration::from_secs(2).min(WARM_IDLE.saturating_sub(idle.elapsed()));
                match tokio::time::timeout(poll, turns.recv()).await {
                    Ok(Some((request, sender))) => break (Some(request), Some(sender)),
                    Ok(None) => return Ok(None),
                    Err(_) => {}
                }
            };
            control.check()?;
            if !owned_listener(Some(pid))? {
                return Err(Error::Unreachable);
            }
            observe(root, &mut governor, clock);
            if governor.decision(WorkClass::Heavy).admission != Admission::Allow {
                return Err(Error::ResourcePressure);
            }
        }
    }
    .await;

    if let Some(turns) = turns {
        turns.close();
    }
    let releasing = Instant::now();
    engine.stop().await?;
    let vram_after = loop {
        if let Some(free) = observe(root, &mut governor, clock).dedicated_vram_free_bytes
            && free.saturating_add(256 * 1024 * 1024) >= vram_before
        {
            break free;
        }
        if releasing.elapsed() >= Duration::from_secs(20) {
            return Err(Error::Uncertain);
        }
        tokio::time::sleep(POLL).await;
    };
    require_no_engine().map_err(|_| Error::Uncertain)?;
    record(&slot, 0)?;
    let completed = operation.map_err(|error| {
        if error == Error::Uncertain {
            Error::Protocol
        } else {
            error
        }
    })?;
    Ok(
        completed.map(|(startup, vram_ready, completion)| ManagedCompletion {
            completion,
            startup,
            release: releasing.elapsed(),
            vram_before,
            vram_ready,
            vram_after,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_context_by_available_vram() {
        assert_eq!(context_for_vram(4096), Ok("4096"));
        assert_eq!(context_for_vram(4027), Ok("2048"));
        assert_eq!(context_for_vram(3967), Err(Error::InsufficientVram(3967)));
        assert_eq!(ContextProfile::Pressure.context(4096), Ok("2048"));
        assert_eq!(
            ContextProfile::Pressure.context(3967),
            Err(Error::InsufficientVram(3967))
        );
    }

    #[test]
    fn gaming_and_standby_latch_session_stop() {
        for profile in [ManagedProfile::Gaming, ManagedProfile::Standby] {
            let control = ManagedControl::default();
            assert_eq!(control.check(), Ok(()));
            control.clone().apply_profile(profile);
            control.apply_profile(ManagedProfile::Balanced);
            assert_eq!(control.check(), Err(Error::ManagedEnginePaused));
        }
    }

    #[test]
    fn critical_governor_sample_drains_and_drops_stalled_generation() {
        let mut governor = ResourceGovernor::new();
        let mut samples = 0;
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(drain_generation(
                std::future::pending::<Result<(), Error>>(),
                Duration::from_millis(2),
                Duration::from_millis(5),
                || {
                    samples += 1;
                    governor.sample(
                        Duration::ZERO,
                        ResourceSample {
                            disk_available_bytes: Some(9 * GIB),
                            ..Default::default()
                        },
                    );
                    assert_eq!(
                        governor.decision(WorkClass::Heavy).admission,
                        Admission::Reject
                    );
                    Some(Error::ResourcePressure)
                },
            ));
        assert_eq!(result, Err(Error::ResourcePressure));
        assert_eq!(samples, 1);
    }

    #[test]
    fn active_generation_can_finish_while_profile_drains() {
        let control = ManagedControl::default();
        let (send, receive) = tokio::sync::oneshot::channel();
        let mut send = Some(send);
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(drain_generation(
                async { receive.await.map_err(|_| Error::Worker) },
                Duration::from_millis(1),
                DRAIN_GRACE,
                || {
                    control.apply_profile(ManagedProfile::Gaming);
                    send.take().unwrap().send(42).unwrap();
                    control.check().err()
                },
            ));
        assert_eq!(result, Ok(42));
        assert_eq!(control.check(), Err(Error::ManagedEnginePaused));
    }
}
