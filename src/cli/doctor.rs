//! The `doctor` command's reports and how each one is rendered.

use serde::Serialize;

use super::dispatch::{AppError, CommandOutput};
use crate::providers::ProviderId;
use crate::types::{ErrorKind, ErrorReport};

/// The default deadline of `doctor`, and of a whole `doctor --live` run.
pub(super) const DOCTOR_TIMEOUT_SECONDS: u64 = 30;
pub(super) const LIVE_TIMEOUT_SECONDS: u64 = 420;

/// Whether the `CI` variable says the process runs in CI: set, non-empty and not `false`.
pub(super) fn ci_environment(value: Option<std::ffi::OsString>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "false")
}

/// Runs the report on one provider, or the all-provider report in the shallow or the offline
/// mode.
pub(super) fn run_report(
    provider: Option<ProviderId>,
    offline: bool,
    timeout_seconds: u64,
) -> Result<CommandOutput, AppError> {
    if let Some(provider) = provider {
        let report = crate::doctor::one_provider(provider, timeout_seconds)?;
        let failure = report.failure().cloned();
        return finish(&report, failure);
    }
    let report = if offline {
        crate::doctor::offline()?
    } else {
        crate::doctor::shallow(timeout_seconds)?
    };
    let failure = report.failure();
    finish(&report, failure)
}

/// Runs the health summary over the `days` before now.
pub(super) fn run_health(days: u32) -> Result<CommandOutput, AppError> {
    let (report, exit_code) = crate::doctor::health(days)?;
    let failure = (exit_code != 0).then(|| {
        ErrorReport::new(
            ErrorKind::Runtime,
            "the health summary flags something failing, degraded or overdue; see `findings`",
        )
    });
    finish(&report, failure)
}

pub(super) fn run_live(
    selection: &crate::live::LiveSelection,
    list: bool,
    timeout_seconds: u64,
) -> Result<CommandOutput, AppError> {
    let live_error = |error| match error {
        crate::live::LiveError::Refused(message) => AppError::Argument(message),
        crate::live::LiveError::Config(error) => AppError::Config(error),
        crate::live::LiveError::Executable(error) => AppError::Runtime(error.to_string()),
    };
    if list {
        return CommandOutput::report(crate::live::list(selection).map_err(live_error)?);
    }
    let (report, exit_code) = crate::live::run(selection, timeout_seconds).map_err(live_error)?;
    let failure = match exit_code {
        0 => None,
        3 => Some(
            ErrorReport::new(
                ErrorKind::Config,
                "no selected Live Check could run; see `checks`",
            )
            .with_hint("each unconfigured check's `message` says what it needs"),
        ),
        _ => Some(ErrorReport::new(
            ErrorKind::Runtime,
            "a Live Check failed or did not start; see `checks`",
        )),
    };
    finish(&report, failure)
}

/// A doctor report, with the standard `error` when it did not succeed.
fn finish(
    report: &impl Serialize,
    failure: Option<ErrorReport>,
) -> Result<CommandOutput, AppError> {
    Ok(CommandOutput::Report {
        fields: serde_json::to_value(report)
            .map_err(|error| AppError::Runtime(error.to_string()))?,
        warnings: Vec::new(),
        failure,
    })
}

#[cfg(test)]
mod tests {
    use super::ci_environment;

    #[test]
    fn only_a_set_non_empty_ci_variable_other_than_false_marks_a_ci_environment() {
        let values = [None, Some(""), Some("false"), Some("true"), Some("1")];

        assert_eq!(
            values.map(|value| ci_environment(value.map(std::ffi::OsString::from))),
            [false, false, false, true, true]
        );
    }
}
