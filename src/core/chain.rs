//! Typed chain runner shared by every ordered fallback loop.
//!
//! Every provider chain, inside each Capability Seam (`engine`) and each
//! platform route chain, performs the same bookkeeping over an ordered step
//! list. This module owns that bookkeeping once:
//! fallback-off head pinning and configured filtering, budget slicing
//! (ADR-0007: [`BudgetPolicy::PrimaryFirst`] for main search, `SlicedEven` for
//! auxiliary seams and platform routes), synthetic
//! skipped/unconfigured attempt records, attempt and diagnostic merging,
//! quality-gate marking, unconsumed-success semantics, the stop at a target
//! that does not exist, and terminal attribution through [`attempt_trace`]. Each call site keeps declaring its
//! own parameters through [`ChainSettings`]; per ADR-0016 steps run strictly
//! sequentially and no in-flight future is ever dropped.

use std::future::Future;

use crate::attempt_trace;
use crate::net::{combine_diagnostics, slice_budget};
use crate::types::ProviderError;
use crate::types::{
    AttemptDisposition, AttemptErrorKind, AttemptTarget, Deadline, ProviderAttempt,
};

/// How the runner divides the remaining deadline across the remaining steps.
#[derive(Clone, Copy)]
pub(crate) enum BudgetPolicy {
    /// Main-search semantics (ADR-0007): each step may spend the entire
    /// remaining budget; fallback value concentrates in fast failures.
    PrimaryFirst,
    /// Auxiliary-seam semantics: split the remaining budget evenly across the
    /// remaining steps; a starved slice records a synthetic skip carrying
    /// `skipped_message` and the chain moves on.
    SlicedEven { skipped_message: &'static str },
}

/// How per-step diagnostics collapse into the outcome diagnostic.
#[derive(Clone, Copy)]
pub(crate) enum DiagnosticMerge {
    /// Provider chains: join every present diagnostic in step order.
    Join,
}

/// How an exhausted chain becomes a [`ProviderError`].
#[derive(Clone, Copy)]
pub(crate) enum TerminalPolicy {
    /// Provider chains: cross-provider attribution over the whole chain via
    /// [`attempt_trace::terminal_attempt`].
    ChainWide { exhausted_message: &'static str },
}

/// The identity a step would record, used for synthetic attempts.
pub(crate) struct StepIdentity {
    pub(crate) provider: &'static str,
    pub(crate) model: Option<String>,
    pub(crate) endpoint_host: Option<String>,
}

/// One ordered step and whether it can run.
pub(crate) struct ChainStep<S> {
    pub(crate) context: S,
    /// `false` entries are dropped unless `fallback_off` pins the chain head;
    /// a pinned unconfigured head records an auth failure and ends the chain.
    pub(crate) configured: bool,
}

/// Per-call-site chain parameters; the runner supplies the bookkeeping.
pub(crate) struct ChainSettings<'a, S> {
    /// Target recorded on synthetic skipped/unconfigured attempts.
    pub(crate) target: AttemptTarget,
    pub(crate) budget_policy: BudgetPolicy,
    pub(crate) fallback_off: bool,
    pub(crate) diagnostic_merge: DiagnosticMerge,
    pub(crate) terminal: TerminalPolicy,
    /// Identity used for synthetic skipped/unconfigured attempts.
    pub(crate) identity: &'a (dyn Fn(&S) -> StepIdentity + Send + Sync),
}

/// A step that produced a value, with its attempts and optional diagnostic.
pub(crate) struct StepSuccess<T> {
    pub(crate) value: T,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

/// A step whose value failed the caller's quality gate.
pub(crate) struct StepRejection {
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
    pub(crate) kind: AttemptErrorKind,
    pub(crate) message: String,
}

/// Typed acceptance for one step's outcome.
pub(crate) enum StepVerdict<T> {
    /// Accept the value: close out the chain successfully.
    Accepted(StepSuccess<T>),
    /// A legitimate empty result: hold it as the unconsumed success, returned
    /// only when no later step is accepted.
    LegitimateEmpty(StepSuccess<T>),
    /// The step succeeded but failed the quality gate: the runner marks its
    /// last attempt failed and continues the chain like a failure.
    QualityRejected(StepRejection),
    /// The step failed.
    Failed(ProviderError),
}

/// A chain that closed out with an accepted or unconsumed value.
pub(crate) struct ChainOutcome<T> {
    pub(crate) value: T,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

impl<T> ChainOutcome<T> {
    /// The same outcome carrying `map` of its value.
    pub(crate) fn map<U>(self, map: impl FnOnce(T) -> U) -> ChainOutcome<U> {
        ChainOutcome {
            value: map(self.value),
            attempts: self.attempts,
            diagnostic: self.diagnostic,
        }
    }
}

/// The attempts recorded before a chain, such as the routes planning skipped or an earlier
/// stage's read, and the diagnostic of that stage.
pub(crate) struct LeadingTrace {
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

impl LeadingTrace {
    /// A trace of `attempts` without a diagnostic.
    pub(crate) const fn new(attempts: Vec<ProviderAttempt>) -> Self {
        Self {
            attempts,
            diagnostic: None,
        }
    }

    /// Leads the result of a chain: these attempts come first and this diagnostic joins the
    /// chain's, on success and on failure.
    pub(crate) fn lead<T>(
        self,
        result: Result<ChainOutcome<T>, ProviderError>,
    ) -> Result<ChainOutcome<T>, ProviderError> {
        let Self {
            mut attempts,
            diagnostic,
        } = self;
        let joined =
            |chain: Option<String>| combine_diagnostics([diagnostic, chain].into_iter().flatten());
        match result {
            Ok(mut outcome) => {
                attempts.append(&mut outcome.attempts);
                outcome.attempts = attempts;
                outcome.diagnostic = joined(outcome.diagnostic);
                Ok(outcome)
            }
            Err(mut error) => {
                attempts.append(&mut error.attempts);
                error.attempts = attempts;
                error.diagnostic = joined(error.diagnostic);
                Err(error)
            }
        }
    }
}

/// Runs `steps` in order under `settings`, merging attempts and diagnostics
/// and closing out through the configured terminal policy.
pub(crate) async fn run_chain<S, T, Run, Fut>(
    steps: Vec<ChainStep<S>>,
    settings: ChainSettings<'_, S>,
    deadline: Deadline,
    mut run: Run,
) -> Result<ChainOutcome<T>, ProviderError>
where
    Run: FnMut(S, Deadline) -> Fut,
    Fut: Future<Output = StepVerdict<T>>,
{
    let steps = runnable_steps(steps, settings.fallback_off);
    let total = steps.len();
    let mut attempts = Vec::new();
    let mut diagnostics = Vec::new();
    let mut unconsumed_success = None;
    for (index, step) in steps.into_iter().enumerate() {
        if !step.configured {
            attempts.push(unconfigured_attempt(
                &(settings.identity)(&step.context),
                settings.target,
            ));
            break;
        }
        let Some(remaining) = deadline.remaining() else {
            break;
        };
        let budget = match settings.budget_policy {
            BudgetPolicy::PrimaryFirst => remaining,
            BudgetPolicy::SlicedEven { skipped_message } => {
                let Some(budget) = slice_budget(remaining, total - index) else {
                    attempts.push(synthetic_attempt(
                        &(settings.identity)(&step.context),
                        settings.target,
                        AttemptDisposition::Skipped,
                        None,
                        skipped_message.to_owned(),
                    ));
                    continue;
                };
                budget
            }
        };
        match run(step.context, Deadline::new(budget)).await {
            StepVerdict::Accepted(mut success) => {
                attempts.append(&mut success.attempts);
                diagnostics.push(success.diagnostic);
                return Ok(ChainOutcome {
                    value: success.value,
                    attempts,
                    diagnostic: merge_diagnostics(settings.diagnostic_merge, diagnostics),
                });
            }
            StepVerdict::LegitimateEmpty(mut success) => {
                attempts.append(&mut success.attempts);
                diagnostics.push(success.diagnostic);
                unconsumed_success = Some(success.value);
            }
            StepVerdict::QualityRejected(mut rejection) => {
                mark_last_attempt_failed(
                    &mut rejection.attempts,
                    rejection.kind,
                    rejection.message,
                );
                attempts.append(&mut rejection.attempts);
                diagnostics.push(rejection.diagnostic);
            }
            StepVerdict::Failed(mut error) => {
                attempts.append(&mut error.attempts);
                diagnostics.push(error.diagnostic);
                // A target that does not exist does not exist for any provider, so a dead link
                // costs one attempt; any other failure may depend on who asked.
                if error.kind == AttemptErrorKind::NotFound {
                    break;
                }
            }
        }
    }
    let diagnostic = merge_diagnostics(settings.diagnostic_merge, diagnostics);
    if let Some(value) = unconsumed_success {
        return Ok(ChainOutcome {
            value,
            attempts,
            diagnostic,
        });
    }
    Err(terminal_error(settings.terminal, attempts, diagnostic))
}

fn runnable_steps<S>(steps: Vec<ChainStep<S>>, fallback_off: bool) -> Vec<ChainStep<S>> {
    if fallback_off {
        steps.into_iter().take(1).collect()
    } else {
        steps.into_iter().filter(|step| step.configured).collect()
    }
}

fn unconfigured_attempt(identity: &StepIdentity, target: AttemptTarget) -> ProviderAttempt {
    let message = format!("{} has no configured credentials", identity.provider);
    synthetic_attempt(
        identity,
        target,
        AttemptDisposition::Failed,
        Some(AttemptErrorKind::Auth),
        message,
    )
}

/// Builds a Skipped attempt for a step that never runs, naming the reason.
pub(crate) fn skipped_attempt(
    target: AttemptTarget,
    provider: &'static str,
    reason: &str,
) -> ProviderAttempt {
    synthetic_attempt(
        &StepIdentity {
            provider,
            model: None,
            endpoint_host: None,
        },
        target,
        AttemptDisposition::Skipped,
        None,
        format!("skipped: {reason}"),
    )
}

/// Marks a step's most recent attempt failed with a quality-gate kind and
/// message; a step that recorded no attempts is left untouched.
pub(crate) fn mark_last_attempt_failed(
    attempts: &mut [ProviderAttempt],
    kind: AttemptErrorKind,
    message: impl Into<String>,
) {
    if let Some(attempt) = attempts.last_mut() {
        attempt.disposition = AttemptDisposition::Failed;
        attempt.error_kind = Some(kind);
        attempt.message = message.into();
    }
}

/// Builds the terminal error of a provider chain: cross-provider attribution
/// over the whole chain, defaulting to a timeout with `exhausted_message`
/// when the chain records no attributable failure.
pub(crate) fn chain_wide_error(
    attempts: Vec<ProviderAttempt>,
    diagnostic: Option<String>,
    exhausted_message: &str,
) -> ProviderError {
    let terminal = attempt_trace::terminal_attempt(&attempts);
    ProviderError {
        kind: terminal
            .and_then(|attempt| attempt.error_kind)
            .unwrap_or(AttemptErrorKind::Timeout),
        message: terminal.map_or_else(
            || exhausted_message.to_owned(),
            |attempt| attempt.message.clone(),
        ),
        attempts,
        diagnostic,
    }
}

fn terminal_error(
    policy: TerminalPolicy,
    attempts: Vec<ProviderAttempt>,
    diagnostic: Option<String>,
) -> ProviderError {
    match policy {
        TerminalPolicy::ChainWide { exhausted_message } => {
            chain_wide_error(attempts, diagnostic, exhausted_message)
        }
    }
}

fn merge_diagnostics(policy: DiagnosticMerge, diagnostics: Vec<Option<String>>) -> Option<String> {
    let present = diagnostics.into_iter().flatten();
    match policy {
        DiagnosticMerge::Join => combine_diagnostics(present),
    }
}

fn synthetic_attempt(
    identity: &StepIdentity,
    target: AttemptTarget,
    disposition: AttemptDisposition,
    error_kind: Option<AttemptErrorKind>,
    message: String,
) -> ProviderAttempt {
    ProviderAttempt {
        provider: identity.provider,
        target,
        disposition,
        error_kind,
        http_status: None,
        duration_ms: 0,
        credential_index: 0,
        retry_count: 0,
        rotation_count: 0,
        anonymous: false,
        message,
        model: identity.model.clone(),
        transport: None,
        endpoint_host: identity.endpoint_host.clone(),
    }
}

#[cfg(test)]
#[path = "chain_tests.rs"]
mod tests;
