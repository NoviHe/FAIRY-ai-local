//! Pure routing decisions. A proposal requires separate consent before execution.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Offline,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Specialist {
    Codex,
    Antigravity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    LocalTool,
    LocalChat,
    LocalScreen,
    ExternalReasoning,
    RepositoryReview(Option<Specialist>),
    Ambiguous,
}

/// A typed suggestion from a future classifier. The suggestion carries no permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentHint {
    Tool,
    Chat,
    Screen,
    Reasoning,
    RepositoryReview,
    Unclear,
}

/// An external preference supplied by the user, independently of the classifier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExternalPreference {
    #[default]
    Unspecified,
    LocalOnly,
    Preferred(Provider),
    Conflicting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    NineRouter,
    Codex,
    Antigravity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataClass {
    Public,
    Personal,
    Project,
    Secret,
    Unknown,
}

/// Request shown for review. Payload stays borrowed and is never formatted for logging.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExternalRequest<'a> {
    pub provider: Provider,
    pub destination: &'a str,
    pub scope: &'a str,
    pub payload: &'a [u8],
    pub data_class: DataClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsentError {
    Offline,
    Secret,
    UnknownData,
    IncompleteRequest,
    Expired,
    RequestChanged,
}

/// One-shot grant minted by an explicit approval event and consumed by validation.
#[must_use]
pub struct ExternalConsent<'a> {
    request: ExternalRequest<'a>,
    approved_at: Instant,
}

impl<'a> ExternalConsent<'a> {
    const TTL: Duration = Duration::from_secs(120);

    pub fn approve(
        mode: Mode,
        reviewed: ExternalRequest<'a>,
        now: Instant,
    ) -> Result<Self, ConsentError> {
        if mode == Mode::Offline {
            return Err(ConsentError::Offline);
        }
        match reviewed.data_class {
            DataClass::Secret => return Err(ConsentError::Secret),
            DataClass::Unknown => return Err(ConsentError::UnknownData),
            _ => {}
        }
        if reviewed.destination.trim().is_empty()
            || reviewed.scope.trim().is_empty()
            || reviewed.payload.is_empty()
        {
            return Err(ConsentError::IncompleteRequest);
        }
        Ok(Self {
            request: reviewed,
            approved_at: now,
        })
    }

    /// Consumes the grant even when validation fails.
    pub fn authorize(
        self,
        mode: Mode,
        request: ExternalRequest<'_>,
        now: Instant,
    ) -> Result<ApprovedRequest<'a>, ConsentError> {
        if mode == Mode::Offline {
            return Err(ConsentError::Offline);
        }
        if now
            .checked_duration_since(self.approved_at)
            .is_none_or(|age| age >= Self::TTL)
        {
            return Err(ConsentError::Expired);
        }
        if request != self.request {
            return Err(ConsentError::RequestChanged);
        }
        Ok(ApprovedRequest(self.request))
    }
}

/// Authorization proof for the reviewed request. Taking its payload consumes the proof.
#[must_use]
pub struct ApprovedRequest<'a>(ExternalRequest<'a>);

/// Carries an approval across worker threads without borrowing UI state.
pub struct OwnedExternalConsent {
    provider: Provider,
    destination: &'static str,
    scope: &'static str,
    payload: Vec<u8>,
    data_class: DataClass,
    approved_at: Instant,
}

impl OwnedExternalConsent {
    pub fn approve(
        mode: Mode,
        provider: Provider,
        destination: &'static str,
        scope: &'static str,
        payload: Vec<u8>,
        data_class: DataClass,
        now: Instant,
    ) -> Result<Self, ConsentError> {
        let reviewed = ExternalRequest {
            provider,
            destination,
            scope,
            payload: &payload,
            data_class,
        };
        let _proof = ExternalConsent::approve(mode, reviewed, now)?;
        Ok(Self {
            provider,
            destination,
            scope,
            payload,
            data_class,
            approved_at: now,
        })
    }

    pub async fn dispatch<R>(self, run: impl AsyncFnOnce(ExternalConsent<'_>) -> R) -> R {
        run(ExternalConsent {
            request: ExternalRequest {
                provider: self.provider,
                destination: self.destination,
                scope: self.scope,
                payload: &self.payload,
                data_class: self.data_class,
            },
            approved_at: self.approved_at,
        })
        .await
    }
}

impl<'a> ApprovedRequest<'a> {
    pub fn into_request(self) -> ExternalRequest<'a> {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    Full,
    Busy,
    BudgetExhausted,
    ReconciliationRequired,
    StaleJob,
    Consent(ConsentError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    Finished,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderFailure {
    InvalidRequestBeforeSubmit,
    UnavailableBeforeSubmit,
    AuthenticationRejected,
    QuotaRejected,
    RateLimited,
    InvalidReadOnlyReply,
    OutcomeUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalFallback {
    Inference,
    Essential,
    Defer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    UseLocal(LocalRoute),
    Defer,
    Reconcile,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DispatchResult<T> {
    Completed {
        provider: Provider,
        response: T,
    },
    Failed {
        job: JobId,
        failure: ProviderFailure,
        recovery: Recovery,
    },
}

/// Adapters must report OutcomeUnknown if submission may have had effects
/// and the result could not be verified. No recovery selects another provider.
pub fn recover_external(
    failure: ProviderFailure,
    fallback: LocalFallback,
) -> (JobOutcome, Recovery) {
    if failure == ProviderFailure::OutcomeUnknown {
        return (JobOutcome::Unknown, Recovery::Reconcile);
    }
    if failure == ProviderFailure::InvalidRequestBeforeSubmit {
        return (JobOutcome::Finished, Recovery::Defer);
    }
    let recovery = match fallback {
        LocalFallback::Inference => Recovery::UseLocal(LocalRoute::Inference),
        LocalFallback::Essential => Recovery::UseLocal(LocalRoute::Deterministic),
        LocalFallback::Defer => Recovery::Defer,
    };
    (JobOutcome::Finished, recovery)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u8);

#[derive(Clone, Copy)]
enum InFlight {
    Active(JobId),
    Unknown(JobId),
}

/// Tracks session admission only. No provider calls are made here.
#[derive(Default)]
pub struct ExternalQueue<'a> {
    pending: VecDeque<ExternalConsent<'a>>,
    session: ExternalSession,
}

/// Session accounting and reconciliation survive the lifetime of a borrowed payload.
#[derive(Default)]
pub struct ExternalSession {
    in_flight: Option<InFlight>,
    submitted: u8,
    specialists_submitted: u8,
}

impl<'a> ExternalQueue<'a> {
    pub fn from_session(session: ExternalSession) -> Self {
        Self {
            pending: VecDeque::new(),
            session,
        }
    }

    /// Discards pending approvals while retaining the session's admission state.
    pub fn into_session(self) -> ExternalSession {
        self.session
    }

    const MAX_PENDING: usize = 2;
    const SESSION_LIMIT: u8 = 5;
    const SPECIALIST_LIMIT: u8 = 2;

    /// Discard reviewed work on an offline transition, even without a dispatch attempt.
    /// Any active or uncertain job still needs an outcome.
    pub fn enter_offline(&mut self) {
        self.pending.clear();
    }

    pub fn enqueue(&mut self, consent: ExternalConsent<'a>) -> Result<(), QueueError> {
        if matches!(self.session.in_flight, Some(InFlight::Unknown(_))) {
            return Err(QueueError::ReconciliationRequired);
        }
        if self.pending.len() >= Self::MAX_PENDING {
            return Err(QueueError::Full);
        }
        self.pending.push_back(consent);
        Ok(())
    }

    /// Rechecks consent immediately before reserving a submission.
    pub fn start_next(
        &mut self,
        mode: Mode,
        now: Instant,
    ) -> Result<Option<(JobId, ApprovedRequest<'a>)>, QueueError> {
        if mode == Mode::Offline {
            self.enter_offline();
            return Err(QueueError::Consent(ConsentError::Offline));
        }
        match self.session.in_flight {
            Some(InFlight::Active(_)) => return Err(QueueError::Busy),
            Some(InFlight::Unknown(_)) => return Err(QueueError::ReconciliationRequired),
            None => {}
        }
        let Some(consent) = self.pending.pop_front() else {
            return Ok(None);
        };
        let request = consent.request;
        let approved = consent
            .authorize(mode, request, now)
            .map_err(QueueError::Consent)?;
        let specialist = matches!(request.provider, Provider::Codex | Provider::Antigravity);
        if self.session.submitted >= Self::SESSION_LIMIT
            || (specialist && self.session.specialists_submitted >= Self::SPECIALIST_LIMIT)
        {
            return Err(QueueError::BudgetExhausted);
        }
        self.session.submitted += 1;
        self.session.specialists_submitted += u8::from(specialist);
        let job = JobId(self.session.submitted);
        self.session.in_flight = Some(InFlight::Active(job));
        Ok(Some((job, approved)))
    }

    pub fn finish(&mut self, job: JobId, outcome: JobOutcome) -> Result<(), QueueError> {
        if !matches!(self.session.in_flight, Some(InFlight::Active(active)) if active == job) {
            return Err(QueueError::StaleJob);
        }
        self.session.in_flight = match outcome {
            JobOutcome::Finished => None,
            JobOutcome::Unknown => {
                self.pending.clear();
                Some(InFlight::Unknown(job))
            }
        };
        Ok(())
    }

    /// Call only after checking the uncertain job's outcome outside the queue.
    pub fn reconcile(&mut self, job: JobId) -> Result<(), QueueError> {
        if !matches!(self.session.in_flight, Some(InFlight::Unknown(unknown)) if unknown == job) {
            return Err(QueueError::StaleJob);
        }
        self.session.in_flight = None;
        Ok(())
    }

    pub fn uncertain_job(&self) -> Option<JobId> {
        match self.session.in_flight {
            Some(InFlight::Unknown(job)) => Some(job),
            _ => None,
        }
    }
}

/// Dispatches one approved request through an injected adapter callback.
/// For H2 the caller supplies a synchronous fake; this function performs no I/O itself.
pub fn dispatch_next<'a, T>(
    queue: &mut ExternalQueue<'a>,
    mode: Mode,
    now: Instant,
    fallback: LocalFallback,
    submit: impl FnOnce(ApprovedRequest<'a>) -> Result<T, ProviderFailure>,
) -> Result<Option<DispatchResult<T>>, QueueError> {
    let Some((job, approved)) = queue.start_next(mode, now)? else {
        return Ok(None);
    };
    let provider = approved.0.provider;
    settle_dispatch(queue, job, provider, fallback, submit(approved)).map(Some)
}

struct AsyncReservation<'queue, 'payload> {
    queue: &'queue mut ExternalQueue<'payload>,
    job: JobId,
}

impl Drop for AsyncReservation<'_, '_> {
    fn drop(&mut self) {
        let _ = self.queue.finish(self.job, JobOutcome::Unknown);
    }
}

/// A dropped dispatch is considered uncertain and requires reconciliation.
pub async fn dispatch_next_async<'a, T, F>(
    queue: &mut ExternalQueue<'a>,
    mode: Mode,
    now: Instant,
    fallback: LocalFallback,
    submit: impl FnOnce(ApprovedRequest<'a>) -> F,
) -> Result<Option<DispatchResult<T>>, QueueError>
where
    F: std::future::Future<Output = Result<T, ProviderFailure>>,
{
    let Some((job, approved)) = queue.start_next(mode, now)? else {
        return Ok(None);
    };
    let provider = approved.0.provider;
    let reservation = AsyncReservation { queue, job };
    let reply = submit(approved).await;
    settle_dispatch(reservation.queue, job, provider, fallback, reply).map(Some)
}

fn settle_dispatch<T>(
    queue: &mut ExternalQueue<'_>,
    job: JobId,
    provider: Provider,
    fallback: LocalFallback,
    reply: Result<T, ProviderFailure>,
) -> Result<DispatchResult<T>, QueueError> {
    let (outcome, result) = match reply {
        Ok(response) => (
            JobOutcome::Finished,
            DispatchResult::Completed { provider, response },
        ),
        Err(failure) => {
            let (outcome, recovery) = recover_external(failure, fallback);
            (
                outcome,
                DispatchResult::Failed {
                    job,
                    failure,
                    recovery,
                },
            )
        }
    };
    queue.finish(job, outcome)?;
    Ok(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalRoute {
    Deterministic,
    Inference,
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Local(LocalRoute),
    Clarify,
    DeferExternal,
    Propose(Provider),
}

/// Maps a typed suggestion and explicit user preference without interpreting free text.
pub fn route_hint(mode: Mode, hint: IntentHint, preference: ExternalPreference) -> Route {
    use ExternalPreference::{Conflicting, LocalOnly, Preferred, Unspecified};
    use IntentHint::{Chat, Reasoning, RepositoryReview, Screen, Tool, Unclear};

    if preference == Conflicting || hint == Unclear {
        return Route::Clarify;
    }
    let intent = match (hint, preference) {
        (Tool, _) => Intent::LocalTool,
        (Chat, _) => Intent::LocalChat,
        (Screen, _) => Intent::LocalScreen,
        (Reasoning | RepositoryReview, LocalOnly) => return Route::DeferExternal,
        (Reasoning, Unspecified | Preferred(Provider::NineRouter)) => Intent::ExternalReasoning,
        (RepositoryReview, Unspecified) => Intent::RepositoryReview(None),
        (RepositoryReview, Preferred(Provider::Codex)) => {
            Intent::RepositoryReview(Some(Specialist::Codex))
        }
        (RepositoryReview, Preferred(Provider::Antigravity)) => {
            Intent::RepositoryReview(Some(Specialist::Antigravity))
        }
        _ => return Route::Clarify,
    };
    route(mode, intent)
}

/// Classifies typed intent only. Provider availability and consent are H2 inputs.
pub fn route(mode: Mode, intent: Intent) -> Route {
    match intent {
        Intent::LocalTool => Route::Local(LocalRoute::Deterministic),
        Intent::LocalChat => Route::Local(LocalRoute::Inference),
        Intent::LocalScreen => Route::Local(LocalRoute::Screen),
        Intent::Ambiguous => Route::Clarify,
        Intent::ExternalReasoning | Intent::RepositoryReview(_) if mode == Mode::Offline => {
            Route::DeferExternal
        }
        Intent::ExternalReasoning => Route::Propose(Provider::NineRouter),
        Intent::RepositoryReview(None | Some(Specialist::Codex)) => Route::Propose(Provider::Codex),
        Intent::RepositoryReview(Some(Specialist::Antigravity)) => {
            Route::Propose(Provider::Antigravity)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: ExternalRequest<'_> = ExternalRequest {
        provider: Provider::NineRouter,
        destination: "synthetic-upstream/model",
        scope: "synthetic-text-only",
        payload: b"reviewed synthetic input",
        data_class: DataClass::Public,
    };

    fn consent(provider: Provider, now: Instant) -> ExternalConsent<'static> {
        ExternalConsent::approve(
            Mode::Hybrid,
            ExternalRequest {
                provider,
                ..REQUEST
            },
            now,
        )
        .unwrap()
    }

    #[test]
    fn dropping_an_async_dispatch_requires_reconciliation_and_discards_pending() {
        use std::{
            future::{Future, pending},
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        queue.enqueue(consent(Provider::Codex, now)).unwrap();
        {
            let mut dispatch = pin!(dispatch_next_async(
                &mut queue,
                Mode::Hybrid,
                now,
                LocalFallback::Defer,
                |_| pending::<Result<(), ProviderFailure>>(),
            ));
            let mut context = Context::from_waker(Waker::noop());
            assert!(matches!(
                dispatch.as_mut().poll(&mut context),
                Poll::Pending
            ));
        }
        let job = queue.uncertain_job().unwrap();
        assert!(matches!(
            queue.start_next(Mode::Hybrid, now),
            Err(QueueError::ReconciliationRequired)
        ));
        queue.reconcile(job).unwrap();
        assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());
    }

    #[test]
    fn dispatch_delivers_exact_reviewed_bytes_once_and_records_provider() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let result = dispatch_next(
            &mut queue,
            Mode::Hybrid,
            now,
            LocalFallback::Defer,
            |approved| {
                assert!(approved.into_request() == REQUEST);
                Ok("synthetic response")
            },
        )
        .unwrap();
        assert_eq!(
            result,
            Some(DispatchResult::Completed {
                provider: Provider::NineRouter,
                response: "synthetic response",
            })
        );
        assert!(
            dispatch_next::<()>(
                &mut queue,
                Mode::Hybrid,
                now,
                LocalFallback::Defer,
                |_| panic!("completed request was submitted again")
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn dispatch_never_calls_adapter_for_expired_or_revoked_work() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let submit = |_| -> Result<(), ProviderFailure> { panic!("invalid grant reached adapter") };
        assert!(matches!(
            dispatch_next(
                &mut queue,
                Mode::Hybrid,
                now + Duration::from_secs(120),
                LocalFallback::Defer,
                submit
            ),
            Err(QueueError::Consent(ConsentError::Expired))
        ));
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        queue.enter_offline();
        assert!(
            dispatch_next(&mut queue, Mode::Hybrid, now, LocalFallback::Defer, submit)
                .unwrap()
                .is_none()
        );
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        assert!(matches!(
            dispatch_next(&mut queue, Mode::Offline, now, LocalFallback::Defer, submit),
            Err(QueueError::Consent(ConsentError::Offline))
        ));
    }

    #[test]
    fn uncertain_adapter_response_blocks_all_further_submission() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        queue.enqueue(consent(Provider::Codex, now)).unwrap();
        let result = dispatch_next::<()>(
            &mut queue,
            Mode::Hybrid,
            now,
            LocalFallback::Inference,
            |_| Err(ProviderFailure::OutcomeUnknown),
        )
        .unwrap();
        let Some(DispatchResult::Failed {
            job,
            failure: ProviderFailure::OutcomeUnknown,
            recovery: Recovery::Reconcile,
        }) = result
        else {
            panic!("uncertain outcome was not retained");
        };
        let submit = |_| -> Result<(), ProviderFailure> { panic!("pending work was replayed") };
        assert!(matches!(
            dispatch_next(
                &mut queue,
                Mode::Hybrid,
                now,
                LocalFallback::Inference,
                submit
            ),
            Err(QueueError::ReconciliationRequired)
        ));
        queue.reconcile(job).unwrap();
        assert!(
            dispatch_next(
                &mut queue,
                Mode::Hybrid,
                now,
                LocalFallback::Inference,
                submit
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn queue_bounds_concurrency_and_clears_pending_when_offline() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let (id, _) = queue.start_next(Mode::Hybrid, now).unwrap().unwrap();
        queue.enqueue(consent(Provider::Codex, now)).unwrap();
        queue.enqueue(consent(Provider::Antigravity, now)).unwrap();
        assert_eq!(
            queue.enqueue(consent(Provider::NineRouter, now)),
            Err(QueueError::Full)
        );
        assert!(matches!(
            queue.start_next(Mode::Hybrid, now),
            Err(QueueError::Busy)
        ));
        assert!(matches!(
            queue.start_next(Mode::Offline, now),
            Err(QueueError::Consent(ConsentError::Offline))
        ));
        queue.finish(id, JobOutcome::Finished).unwrap();
        assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());
    }

    #[test]
    fn unknown_result_blocks_admission_and_does_not_replay_pending_work() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let (id, _) = queue.start_next(Mode::Hybrid, now).unwrap().unwrap();
        queue.enqueue(consent(Provider::Codex, now)).unwrap();
        queue.finish(id, JobOutcome::Unknown).unwrap();
        assert_eq!(
            queue.enqueue(consent(Provider::Codex, now)),
            Err(QueueError::ReconciliationRequired)
        );
        assert!(matches!(
            queue.start_next(Mode::Hybrid, now),
            Err(QueueError::ReconciliationRequired)
        ));
        assert_eq!(
            queue.finish(id, JobOutcome::Finished),
            Err(QueueError::StaleJob)
        );
        queue.reconcile(id).unwrap();
        assert_eq!(queue.reconcile(id), Err(QueueError::StaleJob));
        assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());
    }

    #[test]
    fn definite_mock_failures_can_only_select_an_available_local_fallback() {
        for failure in [
            ProviderFailure::UnavailableBeforeSubmit,
            ProviderFailure::AuthenticationRejected,
            ProviderFailure::QuotaRejected,
            ProviderFailure::RateLimited,
            ProviderFailure::InvalidReadOnlyReply,
        ] {
            for (fallback, expected) in [
                (
                    LocalFallback::Inference,
                    Recovery::UseLocal(LocalRoute::Inference),
                ),
                (
                    LocalFallback::Essential,
                    Recovery::UseLocal(LocalRoute::Deterministic),
                ),
                (LocalFallback::Defer, Recovery::Defer),
            ] {
                assert_eq!(
                    recover_external(failure, fallback),
                    (JobOutcome::Finished, expected)
                );
            }
        }
    }

    #[test]
    fn ambiguous_mock_timeout_freezes_dispatch_even_when_local_is_available() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let (id, _) = queue.start_next(Mode::Hybrid, now).unwrap().unwrap();
        queue.enqueue(consent(Provider::Codex, now)).unwrap();
        let (outcome, recovery) =
            recover_external(ProviderFailure::OutcomeUnknown, LocalFallback::Inference);
        assert_eq!(recovery, Recovery::Reconcile);
        queue.finish(id, outcome).unwrap();
        assert!(matches!(
            queue.start_next(Mode::Hybrid, now),
            Err(QueueError::ReconciliationRequired)
        ));
        queue.reconcile(id).unwrap();
        assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());
    }

    #[test]
    fn queued_grants_expire_and_admission_spends_the_session_budget() {
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        queue.enqueue(consent(Provider::NineRouter, now)).unwrap();
        let later = now + Duration::from_secs(120);
        assert!(matches!(
            queue.start_next(Mode::Hybrid, later),
            Err(QueueError::Consent(ConsentError::Expired))
        ));
        for provider in [Provider::Codex, Provider::Antigravity] {
            queue.enqueue(consent(provider, later)).unwrap();
            let (id, _) = queue.start_next(Mode::Hybrid, later).unwrap().unwrap();
            queue.finish(id, JobOutcome::Finished).unwrap();
        }
        queue.enqueue(consent(Provider::Codex, later)).unwrap();
        assert!(matches!(
            queue.start_next(Mode::Hybrid, later),
            Err(QueueError::BudgetExhausted)
        ));
        for _ in 0..3 {
            queue.enqueue(consent(Provider::NineRouter, later)).unwrap();
            let (id, _) = queue.start_next(Mode::Hybrid, later).unwrap().unwrap();
            queue.finish(id, JobOutcome::Finished).unwrap();
        }
        queue.enqueue(consent(Provider::NineRouter, later)).unwrap();
        assert!(matches!(
            queue.start_next(Mode::Hybrid, later),
            Err(QueueError::BudgetExhausted)
        ));
    }

    #[test]
    fn consent_checks_privacy_and_offline_at_approval_and_dispatch() {
        let now = Instant::now();
        assert!(matches!(
            ExternalConsent::approve(Mode::Offline, REQUEST, now),
            Err(ConsentError::Offline)
        ));
        for (data_class, expected) in [
            (DataClass::Secret, ConsentError::Secret),
            (DataClass::Unknown, ConsentError::UnknownData),
        ] {
            let request = ExternalRequest {
                data_class,
                ..REQUEST
            };
            assert_eq!(
                ExternalConsent::approve(Mode::Hybrid, request, now).err(),
                Some(expected)
            );
        }
        for request in [
            ExternalRequest {
                destination: " ",
                ..REQUEST
            },
            ExternalRequest {
                scope: "",
                ..REQUEST
            },
            ExternalRequest {
                payload: b"",
                ..REQUEST
            },
        ] {
            assert_eq!(
                ExternalConsent::approve(Mode::Hybrid, request, now).err(),
                Some(ConsentError::IncompleteRequest)
            );
        }
        let grant = ExternalConsent::approve(Mode::Hybrid, REQUEST, now).unwrap();
        assert!(matches!(
            grant.authorize(Mode::Offline, REQUEST, now),
            Err(ConsentError::Offline)
        ));
    }

    #[test]
    fn consent_rejects_a_change_to_any_reviewed_field() {
        let now = Instant::now();
        for changed in [
            ExternalRequest {
                provider: Provider::Codex,
                ..REQUEST
            },
            ExternalRequest {
                destination: "other-upstream/model",
                ..REQUEST
            },
            ExternalRequest {
                scope: "other-scope",
                ..REQUEST
            },
            ExternalRequest {
                payload: b"edited synthetic input",
                ..REQUEST
            },
            ExternalRequest {
                data_class: DataClass::Project,
                ..REQUEST
            },
        ] {
            let grant = ExternalConsent::approve(Mode::Hybrid, REQUEST, now).unwrap();
            assert!(matches!(
                grant.authorize(Mode::Hybrid, changed, now),
                Err(ConsentError::RequestChanged)
            ));
        }
    }

    #[test]
    fn consent_expires_at_120_seconds_and_rejects_backwards_time() {
        let now = Instant::now();
        let grant = ExternalConsent::approve(Mode::Hybrid, REQUEST, now).unwrap();
        let approved = grant
            .authorize(Mode::Hybrid, REQUEST, now + Duration::from_millis(119_999))
            .unwrap();
        assert!(approved.into_request() == REQUEST);
        for dispatch in [
            now + Duration::from_secs(120),
            now - Duration::from_millis(1),
        ] {
            let grant = ExternalConsent::approve(Mode::Hybrid, REQUEST, now).unwrap();
            assert!(matches!(
                grant.authorize(Mode::Hybrid, REQUEST, dispatch),
                Err(ConsentError::Expired)
            ));
        }
    }

    #[test]
    fn local_routes_and_clarification_work_in_both_modes() {
        for mode in [Mode::Offline, Mode::Hybrid] {
            for (intent, expected) in [
                (Intent::LocalTool, Route::Local(LocalRoute::Deterministic)),
                (Intent::LocalChat, Route::Local(LocalRoute::Inference)),
                (Intent::LocalScreen, Route::Local(LocalRoute::Screen)),
                (Intent::Ambiguous, Route::Clarify),
            ] {
                assert_eq!(route(mode, intent), expected);
            }
        }
    }

    #[test]
    fn external_intents_are_deferred_offline_and_proposed_in_hybrid() {
        for (intent, provider) in [
            (Intent::ExternalReasoning, Provider::NineRouter),
            (Intent::RepositoryReview(None), Provider::Codex),
            (
                Intent::RepositoryReview(Some(Specialist::Codex)),
                Provider::Codex,
            ),
            (
                Intent::RepositoryReview(Some(Specialist::Antigravity)),
                Provider::Antigravity,
            ),
        ] {
            assert_eq!(route(Mode::default(), intent), Route::DeferExternal);
            assert_eq!(route(Mode::Hybrid, intent), Route::Propose(provider));
        }
    }

    #[test]
    fn local_only_veto_and_ambiguity_never_propose_a_provider() {
        for mode in [Mode::Offline, Mode::Hybrid] {
            for hint in [IntentHint::Reasoning, IntentHint::RepositoryReview] {
                assert_eq!(
                    route_hint(mode, hint, ExternalPreference::LocalOnly),
                    Route::DeferExternal
                );
                assert_eq!(
                    route_hint(mode, hint, ExternalPreference::Conflicting),
                    Route::Clarify
                );
            }
            for preference in [
                ExternalPreference::Unspecified,
                ExternalPreference::LocalOnly,
                ExternalPreference::Preferred(Provider::NineRouter),
                ExternalPreference::Preferred(Provider::Codex),
                ExternalPreference::Preferred(Provider::Antigravity),
                ExternalPreference::Conflicting,
            ] {
                assert_eq!(
                    route_hint(mode, IntentHint::Unclear, preference),
                    Route::Clarify
                );
            }
        }
    }

    #[test]
    fn provider_preferences_never_turn_local_work_into_external_work() {
        for (hint, local) in [
            (IntentHint::Tool, LocalRoute::Deterministic),
            (IntentHint::Chat, LocalRoute::Inference),
            (IntentHint::Screen, LocalRoute::Screen),
        ] {
            for provider in [Provider::NineRouter, Provider::Codex, Provider::Antigravity] {
                assert_eq!(
                    route_hint(Mode::Hybrid, hint, ExternalPreference::Preferred(provider)),
                    Route::Local(local)
                );
            }
        }
    }

    #[test]
    fn only_compatible_preferences_produce_external_proposals_in_hybrid() {
        for (hint, provider, compatible) in [
            (IntentHint::Reasoning, Provider::NineRouter, true),
            (IntentHint::Reasoning, Provider::Codex, false),
            (IntentHint::Reasoning, Provider::Antigravity, false),
            (IntentHint::RepositoryReview, Provider::NineRouter, false),
            (IntentHint::RepositoryReview, Provider::Codex, true),
            (IntentHint::RepositoryReview, Provider::Antigravity, true),
        ] {
            let preference = ExternalPreference::Preferred(provider);
            if compatible {
                assert_eq!(
                    route_hint(Mode::Hybrid, hint, preference),
                    Route::Propose(provider)
                );
                assert_eq!(
                    route_hint(Mode::Offline, hint, preference),
                    Route::DeferExternal
                );
            } else {
                for mode in [Mode::Hybrid, Mode::Offline] {
                    assert_eq!(route_hint(mode, hint, preference), Route::Clarify);
                }
            }
        }
    }
}
