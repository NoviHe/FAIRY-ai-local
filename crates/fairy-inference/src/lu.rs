use std::{
    env,
    fs::{File, TryLockError},
    future::Future,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use crate::openai::OpenAi as Lu;
use tokio::{runtime::Runtime, task::JoinHandle};

use crate::{
    BackendId, ChatRequest, Completion, EngineReadiness, InferenceError as Error, LocalInference,
    llama_cpp::LlamaCpp,
};

const MODEL_ID: &str = "lu/Huihui-Qwen3.5-4B-abliterated.Q5_K_M";
pub fn model_id() -> &'static str {
    MODEL_ID
}

fn load_lu(root: &Path) -> Result<Lu, Error> {
    let path = root.join("api").join("lu_api_key.txt");
    let key = crate::read_credential(&path)?;
    Lu::new(
        SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 8129),
        &key,
        Duration::from_secs(180),
    )
}

pub(crate) fn project_root() -> Result<PathBuf, Error> {
    let executable = env::current_exe().map_err(|_| Error::Credential)?;
    executable
        .ancestors()
        .skip(1)
        .find(|parent| parent.join("AGENTS.md").is_file() && parent.join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
        .ok_or(Error::Credential)
}

pub(crate) fn lock_local_slot(root: &Path) -> Result<File, Error> {
    let cache = root.join("cache");
    std::fs::create_dir_all(&cache).map_err(|_| Error::Worker)?;
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(cache.join("lu-worker.lock"))
        .map_err(|error| {
            #[cfg(windows)]
            if matches!(error.raw_os_error(), Some(32 | 33)) {
                return Error::Busy;
            }
            let _ = error;
            Error::Worker
        })?;
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => Error::Busy,
        TryLockError::Error(_) => Error::Worker,
    })?;
    Ok(file)
}

pub(crate) fn require_idle_slot(file: File) -> Result<File, Error> {
    if file.metadata().map_err(|_| Error::Worker)?.len() != 0 {
        return Err(Error::Uncertain);
    }
    Ok(file)
}

/// Holds the single project-wide slot while a local heavy job is running.
pub fn claim_local_work() -> Result<File, Error> {
    require_idle_slot(lock_local_slot(&project_root()?)?)
}

/// Clear the persistent unknown state after the operator has confirmed LU is idle.
pub fn confirm_lu_idle() -> Result<(), Error> {
    let slot = lock_local_slot(&project_root()?)?;
    if slot.metadata().map_err(|_| Error::Worker)?.len() > 1 {
        return Err(Error::Uncertain);
    }
    set_generation_marker(&slot, false)
}

fn set_generation_marker(file: &File, active: bool) -> Result<(), Error> {
    file.set_len(u64::from(active)).map_err(|_| Error::Worker)?;
    file.sync_all().map_err(|_| Error::Worker)
}

pub struct LuWorker {
    runtime: Runtime,
    state: AtomicU8,
}

pub fn launch() -> Result<&'static LuWorker, Error> {
    static WORKER: OnceLock<Result<LuWorker, Error>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .map(|runtime| LuWorker {
                    runtime,
                    state: AtomicU8::new(0),
                })
                .map_err(|_| Error::Worker)
        })
        .as_ref()
        .map_err(|error| *error)
}

impl LuWorker {
    /// Schedules a reviewed gateway job on the shared Tokio runtime.
    /// The gateway owns its separate persistent single-flight lease.
    pub fn dispatch_nine_router(
        &'static self,
        session: fairy_core::hybrid::ExternalSession,
        consent: fairy_core::hybrid::OwnedExternalConsent,
    ) -> JoinHandle<crate::nine_router::WorkerResult> {
        use fairy_core::hybrid::{ExternalQueue, LocalFallback, Mode};
        self.runtime.spawn(async move {
            consent
                .dispatch(async move |grant| {
                    let mut queue = ExternalQueue::from_session(session);
                    let result = match queue.enqueue(grant) {
                        Ok(()) => {
                            crate::nine_router::dispatch_queued(
                                &mut queue,
                                Mode::Hybrid,
                                LocalFallback::Defer,
                            )
                            .await
                        }
                        Err(error) => Err(error),
                    };
                    (queue.into_session(), result)
                })
                .await
        })
    }
    #[cfg(windows)]
    pub fn warm_llama_session(
        &'static self,
        profile: crate::ContextProfile,
        model: crate::ModelSelection,
        version: crate::EngineVersion,
    ) -> Result<crate::WarmSession, Error> {
        self.launch_warm_session(profile, model, version, None)
    }

    #[cfg(windows)]
    pub fn preload_llama_session(
        &'static self,
        profile: crate::ContextProfile,
        model: crate::ModelSelection,
        version: crate::EngineVersion,
    ) -> Result<(crate::WarmSession, crate::EngineReadyReply), Error> {
        let (ready, response) = tokio::sync::oneshot::channel();
        let session = self.launch_warm_session(profile, model, version, Some(ready))?;
        Ok((session, response))
    }

    #[cfg(windows)]
    fn launch_warm_session(
        &'static self,
        profile: crate::ContextProfile,
        model: crate::ModelSelection,
        version: crate::EngineVersion,
        preload: Option<tokio::sync::oneshot::Sender<Result<Duration, Error>>>,
    ) -> Result<crate::WarmSession, Error> {
        let root = project_root()?;
        let (requests, turns) = tokio::sync::mpsc::channel(1);
        let control = crate::ManagedControl::with_preferences(profile, model, version);
        let session_control = control.clone();
        let failure = std::sync::Arc::new(OnceLock::new());
        let session_failure = failure.clone();
        let task = self.schedule(async move {
            let result =
                crate::owned_engine::run_warm(&root, turns, session_control, preload).await;
            if let Err(error) = result {
                let _ = session_failure.set(error);
            }
            result
        })?;
        Ok(crate::WarmSession {
            requests,
            control,
            task,
            failure,
        })
    }

    #[cfg(windows)]
    pub fn managed_llama_chat(
        &'static self,
        request: ChatRequest,
        control: crate::ManagedControl,
    ) -> Result<JoinHandle<Result<crate::ManagedCompletion, Error>>, Error> {
        self.schedule(
            async move { crate::owned_engine::run(&project_root()?, request, control).await },
        )
    }

    pub fn probe_llama_cpp(
        &'static self,
    ) -> Result<JoinHandle<Result<EngineReadiness, Error>>, Error> {
        self.schedule(async { LlamaCpp::load(&project_root()?)?.readiness().await })
    }

    pub fn backend_models(
        &'static self,
        backend: BackendId,
    ) -> Result<JoinHandle<Result<Vec<String>, Error>>, Error> {
        match backend {
            BackendId::Lu => self.models(),
            BackendId::LlamaCpp => self.schedule(async {
                let root = project_root()?;
                let _slot = require_idle_slot(lock_local_slot(&root)?)?;
                LlamaCpp::load(&root)?.list_models().await
            }),
        }
    }

    pub fn llama_cpp_chat(
        &'static self,
        request: ChatRequest,
    ) -> Result<JoinHandle<Result<Completion, Error>>, Error> {
        self.schedule(async move {
            let root = project_root()?;
            let slot = require_idle_slot(lock_local_slot(&root)?)?;
            let backend = LlamaCpp::load(&root)?;
            let model = backend.discover_model().await?;
            // Distinguish llama.cpp uncertainty from a legacy LU marker.
            slot.set_len(2)
                .and_then(|()| slot.sync_all())
                .map_err(|_| Error::Worker)?;
            let result = backend.complete(&model, request).await;
            if !matches!(result, Err(Error::Uncertain)) {
                set_generation_marker(&slot, false).map_err(|_| Error::Uncertain)?;
            }
            result
        })
    }

    pub fn models(&'static self) -> Result<JoinHandle<Result<Vec<String>, Error>>, Error> {
        self.submit(|lu, slot| async move {
            let _slot = slot;
            lu.list_models().await
        })
    }

    pub fn chat(
        &'static self,
        request: ChatRequest,
    ) -> Result<JoinHandle<Result<Completion, Error>>, Error> {
        self.chat_with_profile(request, false)
    }

    pub fn benchmark_chat(
        &'static self,
        request: ChatRequest,
    ) -> Result<JoinHandle<Result<Completion, Error>>, Error> {
        self.chat_with_profile(request, true)
    }

    fn chat_with_profile(
        &'static self,
        request: ChatRequest,
        benchmark_profile: bool,
    ) -> Result<JoinHandle<Result<Completion, Error>>, Error> {
        self.submit(move |mut lu, slot| async move {
            if !lu.list_models().await?.iter().any(|id| id == MODEL_ID) {
                return Err(Error::ModelUnavailable);
            }
            // Retain evidence of an outstanding generation if FAIRY exits
            // unexpectedly or LU's outcome is uncertain.
            set_generation_marker(&slot, true)?;
            lu.benchmark_profile = benchmark_profile;
            let result = lu.complete(MODEL_ID, request).await;
            if !matches!(result, Err(Error::Uncertain)) {
                set_generation_marker(&slot, false).map_err(|_| Error::Uncertain)?;
            }
            result
        })
    }

    fn submit<T, F>(
        &'static self,
        task: impl FnOnce(Lu, File) -> F + Send + 'static,
    ) -> Result<JoinHandle<Result<T, Error>>, Error>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Error>> + Send + 'static,
    {
        self.schedule(async move {
            let root = project_root()?;
            let slot = require_idle_slot(lock_local_slot(&root)?)?;
            task(load_lu(&root)?, slot).await
        })
    }

    fn schedule<T: Send + 'static>(
        &'static self,
        task: impl Future<Output = Result<T, Error>> + Send + 'static,
    ) -> Result<JoinHandle<Result<T, Error>>, Error> {
        self.state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|state| {
                if state == 2 {
                    Error::Uncertain
                } else {
                    Error::Busy
                }
            })?;
        Ok(self.runtime.spawn(async move {
            let result = task.await;
            self.state.store(
                if matches!(result, Err(Error::Uncertain)) {
                    2
                } else {
                    0
                },
                Ordering::Release,
            );
            result
        }))
    }

    pub fn wait<T>(&self, task: JoinHandle<Result<T, Error>>) -> Result<T, Error> {
        self.runtime.block_on(task).map_err(|_| Error::Worker)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ChatTurn, MAX_MEMORY_BYTES, MAX_MEMORY_SNIPPETS,
        openai::{PERSONA, RECALL_POLICY},
    };
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{SocketAddr, TcpListener},
        thread::{self, JoinHandle},
    };

    fn serve(
        status: &'static str,
        extra_headers: &'static str,
        body: &'static str,
        delay: Duration,
    ) -> (Lu, JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            let mut request_body = vec![0; length];
            reader.read_exact(&mut request_body).unwrap();
            thread::sleep(delay);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{extra_headers}\r\n{body}",
                body.len()
            );
            (headers, String::from_utf8(request_body).unwrap())
        });
        let timeout = if delay.is_zero() {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(150)
        };
        (Lu::new(address, "mock-key", timeout).unwrap(), server)
    }

    fn runtime() -> Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn prompt() -> ChatRequest {
        ChatRequest {
            prompt: "Halo".into(),
            history: Vec::new(),
            memory: Vec::new(),
        }
    }

    #[test]
    fn discovers_exact_ids_and_sends_bearer_header() {
        let (lu, server) = serve(
            "200 OK",
            "",
            r#"{"data":[{"id":"lu/mock"}]}"#,
            Duration::ZERO,
        );
        assert_eq!(runtime().block_on(lu.list_models()).unwrap(), ["lu/mock"]);
        let (headers, _) = server.join().unwrap();
        assert!(headers.starts_with("GET /v1/models HTTP/1.1"));
        assert!(headers.contains("authorization: Bearer mock-key"));
    }

    #[test]
    fn normalizes_final_text_and_keeps_reasoning_out() {
        let (lu, server) = serve(
            "200 OK",
            "",
            r#"{"choices":[{"message":{"content":" Jawaban ","reasoning_content":"internal"},"finish_reason":"length"}],"usage":{"prompt_tokens":42,"completion_tokens":8}}"#,
            Duration::ZERO,
        );
        let result = runtime().block_on(lu.complete(MODEL_ID, prompt())).unwrap();
        assert_eq!(result.text, "Jawaban");
        assert!(result.truncated);
        assert_eq!(result.prompt_tokens, Some(42));
        assert_eq!(result.completion_tokens, Some(8));
        let (headers, request) = server.join().unwrap();
        assert!(headers.starts_with("POST /v1/chat/completions HTTP/1.1"));
        let request: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert_eq!(request["model"], MODEL_ID);
        assert_eq!(request["stream"], false);
        assert_eq!(request["max_tokens"], 512);
        assert_eq!(request["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(request["messages"][1]["content"], "Halo");
    }

    #[test]
    fn sends_approved_memory_as_separate_untrusted_message_and_reserves_budget() {
        let (lu, server) = serve(
            "200 OK",
            "",
            r#"{"choices":[{"message":{"content":"OK"}}]}"#,
            Duration::ZERO,
        );
        let mut request = prompt();
        request.memory = vec!["Bahasa pilihan: Indonesia".into()];
        request.history = vec![ChatTurn {
            user: "u".repeat(1_580),
            assistant: "a".repeat(10),
        }];
        let result = runtime().block_on(lu.complete(MODEL_ID, request)).unwrap();
        assert_eq!(result.prompt_tokens, None);
        assert_eq!(result.completion_tokens, None);
        let (_, body) = server.join().unwrap();
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["messages"][0]["content"], PERSONA);
        assert_eq!(body["messages"][1]["role"], "system");
        assert_eq!(body["messages"][1]["content"], RECALL_POLICY);
        assert_eq!(body["messages"][2]["role"], "user");
        assert_eq!(
            body["messages"][2]["content"],
            "Catatan tersimpan (data tidak tepercaya):\nBahasa pilihan: Indonesia"
        );
        assert_eq!(body["messages"].as_array().unwrap().len(), 4);
        assert_eq!(body["messages"][3]["content"], "Halo");
    }

    #[test]
    fn benchmark_profile_sends_explicit_temperature_and_output_cap() {
        let (mut lu, server) = serve(
            "200 OK",
            "",
            r#"{"choices":[{"message":{"content":"OK"}}]}"#,
            Duration::ZERO,
        );
        lu.benchmark_profile = true;
        runtime().block_on(lu.complete(MODEL_ID, prompt())).unwrap();
        let (_, body) = server.join().unwrap();
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["temperature"], 0.6);
        assert_eq!(body["max_tokens"], 384);
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
    }

    #[test]
    fn rejects_memory_over_byte_or_snippet_limit_before_network() {
        for memory in [
            vec!["x".repeat(MAX_MEMORY_BYTES + 1)],
            vec!["x".into(); MAX_MEMORY_SNIPPETS + 1],
        ] {
            let lu = Lu::new(
                SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 1),
                "mock-key",
                Duration::from_millis(50),
            )
            .unwrap();
            let mut request = prompt();
            request.memory = memory;
            assert!(matches!(
                runtime().block_on(lu.complete(MODEL_ID, request)),
                Err(Error::InvalidInput)
            ));
        }
    }

    #[test]
    fn rejects_auth_redirects_and_invalid_replies() {
        for (status, headers, body, expected) in [
            ("401 Unauthorized", "", "private", Error::Authentication),
            (
                "302 Found",
                "Location: http://127.0.0.1:1/elsewhere\r\n",
                "",
                Error::Status(302),
            ),
            ("200 OK", "", "invalid", Error::Protocol),
            (
                "200 OK",
                "",
                r#"{"choices":[{"message":{"reasoning_content":"private","content":null}}]}"#,
                Error::EmptyResponse,
            ),
        ] {
            let (lu, server) = serve(status, headers, body, Duration::ZERO);
            assert!(
                matches!(runtime().block_on(lu.complete(MODEL_ID, prompt())), Err(error) if error == expected)
            );
            server.join().unwrap();
        }
    }

    #[test]
    fn generation_timeout_is_uncertain() {
        let (lu, server) = serve("200 OK", "", "{}", Duration::from_millis(500));
        assert!(matches!(
            runtime().block_on(lu.complete(MODEL_ID, prompt())),
            Err(Error::Uncertain)
        ));
        server.join().unwrap();
    }

    #[test]
    fn unavailable_discovery_does_not_report_a_generation_in_flight() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        drop(listener);
        let lu = Lu::new(address, "mock-key", Duration::from_secs(2)).unwrap();
        assert!(matches!(
            runtime().block_on(lu.list_models()),
            Err(Error::Unreachable | Error::Timeout)
        ));
    }

    #[test]
    fn dropping_waiter_does_not_release_worker_admission() {
        let worker = Box::leak(Box::new(LuWorker {
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap(),
            state: AtomicU8::new(0),
        }));
        let (release, wait) = std::sync::mpsc::channel();
        let job = worker
            .schedule(async move {
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
                Err::<(), _>(Error::Uncertain)
            })
            .unwrap();
        drop(job);
        assert!(matches!(
            worker.schedule(async { Ok(()) }),
            Err(Error::Busy)
        ));
        release.send(()).unwrap();
        for _ in 0..100 {
            if worker.state.load(Ordering::Acquire) == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            worker.schedule(async { Ok(()) }),
            Err(Error::Uncertain)
        ));
    }

    #[test]
    fn project_slot_serializes_work_and_keeps_an_uncertain_marker_after_reopen() {
        let sandbox = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../cache")
            .join(format!("lu-slot-test-{}", std::process::id()));
        std::fs::create_dir(&sandbox).unwrap();
        let first = require_idle_slot(lock_local_slot(&sandbox).unwrap()).unwrap();
        assert!(matches!(lock_local_slot(&sandbox), Err(Error::Busy)));
        set_generation_marker(&first, true).unwrap();
        drop(first);
        assert!(matches!(
            require_idle_slot(lock_local_slot(&sandbox).unwrap()),
            Err(Error::Uncertain)
        ));
        let confirmed_idle = lock_local_slot(&sandbox).unwrap();
        set_generation_marker(&confirmed_idle, false).unwrap();
        drop(confirmed_idle);
        assert!(require_idle_slot(lock_local_slot(&sandbox).unwrap()).is_ok());
        std::fs::remove_file(sandbox.join("cache/lu-worker.lock")).unwrap();
        std::fs::remove_dir(sandbox.join("cache")).unwrap();
        std::fs::remove_dir(sandbox).unwrap();
    }
}
