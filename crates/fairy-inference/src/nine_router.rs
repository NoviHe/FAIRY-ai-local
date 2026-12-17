//! Text-only 9Router contract and consent-bound loopback transport.

use fairy_core::hybrid::{
    ApprovedRequest, DispatchResult, ExternalQueue, ExternalSession, LocalFallback, Mode, Provider,
    ProviderFailure, QueueError, dispatch_next_async,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{InferenceError, openai::OpenAi};

pub const TEXT_SCOPE: &str = "9router:text-only";
pub const FAIRY_MODEL: &str = "ari/deepseek-v4.1-flash-1017";
const MAX_TEXT: usize = 8 * 1024;
const MAX_WIRE: usize = 64 * 1024;
const OUTPUT_TOKEN_LIMIT: u16 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractError {
    InvalidDestination,
    InvalidPayload,
    SensitiveText,
    ConsentMismatch,
    InvalidReply,
    ModelMismatch,
}

/// Exact upstream/model identifier, scoped to text. This shape is not proof
/// that the running gateway disables aliases, retries, or fallback.
pub struct TextRoute<'a> {
    model: &'a str,
}

impl Default for TextRoute<'static> {
    fn default() -> Self {
        Self { model: FAIRY_MODEL }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Chat<'a> {
    model: &'a str,
    stream: bool,
    max_tokens: u16,
    messages: [Message<'a>; 1],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message<'a> {
    role: &'a str,
    content: String,
}

#[derive(Deserialize)]
struct Reply {
    model: Option<String>,
    choices: [Choice; 1],
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: ReplyMessage,
}

#[derive(Deserialize)]
struct ReplyMessage {
    role: String,
    content: String,
    tool_calls: Option<serde_json::Value>,
    function_call: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct Usage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

pub struct TextReply {
    pub text: String,
    pub usage: Option<Usage>,
    pub truncated: bool,
    pub reported_model: Option<String>,
}

pub type WorkerResult = (
    ExternalSession,
    Result<Option<DispatchResult<TextReply>>, QueueError>,
);

impl<'a> TextRoute<'a> {
    pub fn new(model: &'a str) -> Result<Self, ContractError> {
        let valid_part = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':')
                })
        };
        let mut parts = model.split('/');
        if model.len() > 160
            || !parts.next().is_some_and(valid_part)
            || !parts.next().is_some_and(valid_part)
            || !parts.all(valid_part)
        {
            return Err(ContractError::InvalidDestination);
        }
        Ok(Self { model })
    }

    pub fn preview_payload(&self, text: &str) -> Result<Vec<u8>, ContractError> {
        validate_prompt(text)?;
        serde_json::to_vec(&Chat {
            model: self.model,
            stream: false,
            max_tokens: OUTPUT_TOKEN_LIMIT,
            messages: [Message {
                role: "user",
                content: text.into(),
            }],
        })
        .map_err(|_| ContractError::InvalidPayload)
    }

    /// Returns the exact approved wire bytes. No implicit history or tool schema is added.
    pub fn authorize_payload<'b>(
        &self,
        approved: ApprovedRequest<'b>,
    ) -> Result<&'b [u8], ContractError> {
        let request = approved.into_request();
        if request.provider != Provider::NineRouter
            || request.destination != self.model
            || request.scope != TEXT_SCOPE
        {
            return Err(ContractError::ConsentMismatch);
        }
        if request.payload.len() > MAX_WIRE {
            return Err(ContractError::InvalidPayload);
        }
        let chat: Chat<'_> =
            serde_json::from_slice(request.payload).map_err(|_| ContractError::InvalidPayload)?;
        let [message] = chat.messages;
        if chat.model != self.model
            || chat.stream
            || chat.max_tokens != OUTPUT_TOKEN_LIMIT
            || message.role != "user"
        {
            return Err(ContractError::InvalidPayload);
        }
        validate_prompt(&message.content)?;
        Ok(request.payload)
    }

    pub fn decode_reply(&self, bytes: &[u8]) -> Result<TextReply, ContractError> {
        if bytes.len() > MAX_WIRE {
            return Err(ContractError::InvalidReply);
        }
        let reply: Reply =
            serde_json::from_slice(bytes).map_err(|_| ContractError::InvalidReply)?;
        let expected_upstream_model = self.model.split_once('/').map(|(_, model)| model);
        if reply.model.as_deref().is_some_and(|model| {
            model != self.model
                && !(self.model == FAIRY_MODEL && Some(model) == expected_upstream_model)
        }) {
            return Err(ContractError::ModelMismatch);
        }
        let [choice] = reply.choices;
        let message = choice.message;
        if message.role != "assistant"
            || message.tool_calls.is_some()
            || message.function_call.is_some()
            || !valid_text(&message.content)
            || !matches!(choice.finish_reason.as_str(), "stop" | "length")
        {
            return Err(ContractError::InvalidReply);
        }
        Ok(TextReply {
            text: message.content,
            usage: reply.usage,
            truncated: choice.finish_reason == "length",
            reported_model: reply.model,
        })
    }
}

fn valid_text(text: &str) -> bool {
    text.len() <= MAX_TEXT && !text.trim().is_empty()
}

/// Bounded heuristic for common credential and contact patterns.
/// An accepted prompt still needs explicit public-data confirmation.
fn validate_prompt(text: &str) -> Result<(), ContractError> {
    if !valid_text(text) {
        return Err(ContractError::InvalidPayload);
    }
    let lower = text.to_ascii_lowercase();
    let private_key = lower.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("-----begin ") && line.contains("private key-----")
    });
    let labelled_secret = lower.lines().any(|line| {
        line.split_once(['=', ':']).is_some_and(|(label, value)| {
            matches!(
                label
                    .trim()
                    .trim_matches(['"', '\''])
                    .replace([' ', '-'], "_")
                    .as_str(),
                "api_key"
                    | "apikey"
                    | "access_token"
                    | "refresh_token"
                    | "client_secret"
                    | "password"
                    | "passwd"
                    | "authorization"
                    | "secret_key"
            ) && !value.trim().is_empty()
        })
    });
    let mut parts = text
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | ',' | ';' | '(' | ')')
        })
        .filter(|part| !part.is_empty());
    let mut bearer = false;
    let sensitive_token = parts.any(|part| {
        let previous_bearer = std::mem::replace(&mut bearer, part.eq_ignore_ascii_case("bearer"));
        (previous_bearer && part.len() >= 12)
            || ["sk-", "ghp_", "github_pat_", "xoxb-", "xoxp-"]
                .iter()
                .any(|prefix| {
                    part.find(prefix)
                        .is_some_and(|start| part.len() - start >= 20)
                })
            || part.split_once('@').is_some_and(|(user, domain)| {
                !user.is_empty()
                    && domain.rsplit_once('.').is_some_and(|(host, suffix)| {
                        !host.is_empty() && suffix.trim_end_matches('.').len() >= 2
                    })
            })
    });
    if private_key || labelled_secret || sensitive_token {
        return Err(ContractError::SensitiveText);
    }
    Ok(())
}

/// Executes the approved text request on the pinned loopback endpoint.
/// The caller owns queue reservation and records the outcome.
pub async fn submit_approved(
    mode: Mode,
    approved: ApprovedRequest<'_>,
) -> Result<TextReply, ProviderFailure> {
    let route = TextRoute::default();
    let payload = reviewed_payload(mode, &route, approved)?;
    let root = crate::lu::project_root().map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    #[cfg(windows)]
    let key_path = crate::owned_engine::project_file(&root, "api/9router-fairy.key")
        .map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    #[cfg(not(windows))]
    let key_path = root.join("api/9router-fairy.key");
    let key =
        crate::read_credential(&key_path).map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 20128);
    let client = OpenAi::new(addr, &key, Duration::from_secs(90))
        .map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    let lease = reserve_live_slot(&root)?;
    let result = send_reviewed(&client, &route, payload).await;
    if !matches!(result, Err(ProviderFailure::OutcomeUnknown)) {
        record_live_slot(&lease, 0)?;
    }
    result
}

fn reserve_live_slot(root: &Path) -> Result<File, ProviderFailure> {
    let mut file = open_live_slot(root, true)?.ok_or(ProviderFailure::UnavailableBeforeSubmit)?;
    if read_live_slot(&mut file)?.is_some() {
        return Err(ProviderFailure::OutcomeUnknown);
    }
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let record = format!(
        "{}-{}-{sequence}\n{}\n",
        std::process::id(),
        epoch.as_nanos(),
        epoch.as_secs()
    );
    file.write_all(record.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|_| ProviderFailure::OutcomeUnknown)?;
    Ok(file)
}

#[derive(Debug, PartialEq, Eq)]
pub struct UncertainRequest {
    pub id: String,
    pub started_unix_seconds: u64,
}

pub fn reconciliation_status() -> Result<Option<UncertainRequest>, ProviderFailure> {
    let root = crate::lu::project_root().map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    read_reconciliation_status(&root)
}

fn read_reconciliation_status(root: &Path) -> Result<Option<UncertainRequest>, ProviderFailure> {
    match open_live_slot(root, false)? {
        Some(mut slot) => read_live_slot(&mut slot),
        None => Ok(None),
    }
}

/// Operator confirmation is accepted only for the currently recorded attempt.
pub fn confirm_gateway_outcome(id: &str) -> Result<(), ProviderFailure> {
    let root = crate::lu::project_root().map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    confirm_gateway_outcome_at(&root, id)
}

fn confirm_gateway_outcome_at(root: &Path, id: &str) -> Result<(), ProviderFailure> {
    let mut slot =
        open_live_slot(root, false)?.ok_or(ProviderFailure::InvalidRequestBeforeSubmit)?;
    if !read_live_slot(&mut slot)?.is_some_and(|request| request.id == id) {
        return Err(ProviderFailure::InvalidRequestBeforeSubmit);
    }
    record_live_slot(&slot, 0)
}

fn read_live_slot(file: &mut File) -> Result<Option<UncertainRequest>, ProviderFailure> {
    let mut record = String::new();
    file.take(129)
        .read_to_string(&mut record)
        .map_err(|_| ProviderFailure::OutcomeUnknown)?;
    if record.is_empty() {
        return Ok(None);
    }
    let mut lines = record.lines();
    let id = lines
        .next()
        .filter(|id| {
            id.len() <= 80
                && id.split('-').count() == 3
                && id
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        })
        .ok_or(ProviderFailure::OutcomeUnknown)?;
    let started_unix_seconds = lines
        .next()
        .and_then(|time| time.parse::<u64>().ok())
        .filter(|_| lines.next().is_none() && record.len() <= 128)
        .ok_or(ProviderFailure::OutcomeUnknown)?;
    Ok(Some(UncertainRequest {
        id: id.into(),
        started_unix_seconds,
    }))
}

fn open_live_slot(root: &Path, create: bool) -> Result<Option<File>, ProviderFailure> {
    let cache = root.join("cache");
    let path = cache.join("9router-in-flight.lock");
    let safe = |metadata: &fs::Metadata| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & 0x400 == 0
        }
        #[cfg(not(windows))]
        !metadata.file_type().is_symlink()
    };
    if !fs::symlink_metadata(&cache).is_ok_and(|metadata| metadata.is_dir() && safe(&metadata)) {
        return Err(ProviderFailure::UnavailableBeforeSubmit);
    }
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && safe(&metadata) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
        }
        _ => return Err(ProviderFailure::UnavailableBeforeSubmit),
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)
        .map_err(|_| ProviderFailure::UnavailableBeforeSubmit)?;
    file.try_lock()
        .map_err(|_| ProviderFailure::OutcomeUnknown)?;
    Ok(Some(file))
}

fn record_live_slot(file: &File, length: u64) -> Result<(), ProviderFailure> {
    file.set_len(length)
        .and_then(|()| file.sync_all())
        .map_err(|_| ProviderFailure::OutcomeUnknown)
}

/// Runs one queued 9Router job on a Tokio worker. The queue is owned by the
/// caller and retains unknown outcomes if the dispatch is interrupted.
pub async fn dispatch_queued<'a>(
    queue: &mut ExternalQueue<'a>,
    mode: Mode,
    fallback: LocalFallback,
) -> Result<Option<DispatchResult<TextReply>>, QueueError> {
    dispatch_next_async(queue, mode, Instant::now(), fallback, |approved| {
        submit_approved(mode, approved)
    })
    .await
}

pub(crate) fn reviewed_payload<'a>(
    mode: Mode,
    route: &TextRoute<'_>,
    approved: ApprovedRequest<'a>,
) -> Result<&'a [u8], ProviderFailure> {
    if mode == Mode::Offline {
        return Err(ProviderFailure::InvalidRequestBeforeSubmit);
    }
    route
        .authorize_payload(approved)
        .map_err(|_| ProviderFailure::InvalidRequestBeforeSubmit)
}

pub(crate) async fn send_reviewed(
    client: &OpenAi,
    route: &TextRoute<'_>,
    payload: &[u8],
) -> Result<TextReply, ProviderFailure> {
    let reply = client
        .post_reviewed_chat(payload.to_vec(), MAX_WIRE)
        .await
        .map_err(|error| match error {
            InferenceError::Unreachable => ProviderFailure::UnavailableBeforeSubmit,
            InferenceError::Authentication => ProviderFailure::AuthenticationRejected,
            InferenceError::Status(429) => ProviderFailure::RateLimited,
            _ => ProviderFailure::OutcomeUnknown,
        })?;
    route.decode_reply(&reply).map_err(|error| match error {
        ContractError::ModelMismatch => ProviderFailure::OutcomeUnknown,
        _ => ProviderFailure::InvalidReadOnlyReply,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fairy_core::hybrid::{DataClass, ExternalConsent, ExternalRequest, Mode};
    use std::time::Instant;

    const MODEL: &str = "fixture/text-model";

    #[test]
    fn live_slot_is_exclusive_and_retains_uncertainty_after_reopen() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cache");
        let root = cache.join(format!(
            "9router-lease-test-{}-{unique}",
            std::process::id()
        ));
        let fixture_cache = root.join("cache");
        fs::create_dir_all(&fixture_cache).unwrap();
        let first = reserve_live_slot(&root).unwrap();
        assert!(reserve_live_slot(&root).is_err());
        record_live_slot(&first, 0).unwrap();
        drop(first);
        let second = reserve_live_slot(&root).unwrap();
        drop(second);
        let recorded = read_reconciliation_status(&root).unwrap().unwrap();
        assert!(recorded.started_unix_seconds > 0);
        assert!(matches!(
            reserve_live_slot(&root),
            Err(ProviderFailure::OutcomeUnknown)
        ));
        assert_eq!(
            confirm_gateway_outcome_at(&root, "1-2-3"),
            Err(ProviderFailure::InvalidRequestBeforeSubmit)
        );
        assert_eq!(
            read_reconciliation_status(&root).unwrap().unwrap(),
            recorded
        );
        confirm_gateway_outcome_at(&root, &recorded.id).unwrap();
        assert!(read_reconciliation_status(&root).unwrap().is_none());
        assert!(confirm_gateway_outcome_at(&root, &recorded.id).is_err());
        fs::remove_file(fixture_cache.join("9router-in-flight.lock")).unwrap();
        fs::remove_dir(fixture_cache).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn default_route_uses_the_owner_selected_exact_model() {
        let route = TextRoute::default();
        let payload = route.preview_payload("Sintetis").unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(wire["model"], "ari/deepseek-v4.1-flash-1017");
        assert_eq!(wire["max_tokens"], 512);
    }

    #[test]
    fn sensitive_text_is_blocked_in_preview_and_rechecked_after_approval() {
        let route = TextRoute::default();
        for example in [
            "API key: synthetic-fixture",
            "Authorization: Bearer  synthetic-fixture-token",
            "-----BEGIN PRIVATE KEY-----",
            "Hubungi orang@example.test",
            "Nilai ghp_syntheticfixturekey12345",
        ] {
            assert!(matches!(
                route.preview_payload(example),
                Err(ContractError::SensitiveText)
            ));
            let payload = serde_json::to_vec(&serde_json::json!({
                "model": FAIRY_MODEL, "stream": false, "max_tokens": 512,
                "messages": [{"role":"user", "content":example}]
            }))
            .unwrap();
            let request = ExternalRequest {
                provider: Provider::NineRouter,
                destination: FAIRY_MODEL,
                scope: TEXT_SCOPE,
                payload: &payload,
                data_class: DataClass::Public,
            };
            assert_eq!(
                route.authorize_payload(approved(request)),
                Err(ContractError::SensitiveText)
            );
        }
        assert!(
            route
                .preview_payload("Jelaskan cara kerja API key dalam dua kalimat.")
                .is_ok()
        );
    }

    fn approved(request: ExternalRequest<'_>) -> ApprovedRequest<'_> {
        let now = Instant::now();
        ExternalConsent::approve(Mode::Hybrid, request, now)
            .unwrap()
            .authorize(Mode::Hybrid, request, now)
            .unwrap()
    }

    #[test]
    fn exact_reviewed_payload_requires_matching_provider_destination_and_scope() {
        let route = TextRoute::new(MODEL).unwrap();
        let payload = route.preview_payload("Pesan sintetis").unwrap();
        let request = ExternalRequest {
            provider: Provider::NineRouter,
            destination: MODEL,
            scope: TEXT_SCOPE,
            payload: &payload,
            data_class: DataClass::Public,
        };
        assert_eq!(
            route.authorize_payload(approved(request)),
            Ok(payload.as_slice())
        );
        for changed in [
            ExternalRequest {
                provider: Provider::Codex,
                ..request
            },
            ExternalRequest {
                destination: "other/model",
                ..request
            },
            ExternalRequest {
                scope: "other-scope",
                ..request
            },
        ] {
            assert_eq!(
                route.authorize_payload(approved(changed)),
                Err(ContractError::ConsentMismatch)
            );
        }
        let tool_payload = br#"{"model":"fixture/text-model","stream":false,"max_tokens":512,"messages":[{"role":"user","content":"text"}],"tools":[]}"#;
        assert_eq!(
            route.authorize_payload(approved(ExternalRequest {
                payload: tool_payload,
                ..request
            })),
            Err(ContractError::InvalidPayload)
        );
        assert!(TextRoute::new("combo").is_err());
    }

    #[test]
    fn reply_preserves_unknown_usage_and_rejects_wrong_model_and_tools() {
        let route = TextRoute::new(MODEL).unwrap();
        let result = route.decode_reply(br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Jawaban"}}]}"#).unwrap();
        assert_eq!(result.text, "Jawaban");
        assert!(result.usage.is_none());
        assert!(result.reported_model.is_none());
        assert!(matches!(
            route.decode_reply(br#"{"model":"other/model","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Jawaban"}}]}"#),
            Err(ContractError::ModelMismatch)
        ));
        assert!(matches!(
            route.decode_reply(br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Jawaban","tool_calls":[{}]}}]}"#),
            Err(ContractError::InvalidReply)
        ));
    }

    #[test]
    fn selected_route_accepts_observed_unqualified_id_but_rejects_other_prefixes() {
        let route = TextRoute::default();
        let decode = |model: &str| {
            route.decode_reply(&serde_json::to_vec(&serde_json::json!({
                "model": model,
                "choices": [{"finish_reason":"stop", "message":{"role":"assistant","content":"OK"}}]
            })).unwrap())
        };
        let model = "deepseek-v4.1-flash-1017";
        assert_eq!(
            decode(model).unwrap().reported_model.as_deref(),
            Some(model)
        );
        assert!(matches!(
            decode("other/deepseek-v4.1-flash-1017"),
            Err(ContractError::ModelMismatch)
        ));
    }
}
