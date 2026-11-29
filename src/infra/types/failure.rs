//! The failure object every command prints: its code and exit code, and what the caller can
//! act on.

use serde::Serialize;

use super::{ErrorKind, Platform};

/// The most characters a failure message keeps, so the failure payload stays within its bound.
const MESSAGE_MAX_CHARS: usize = 500;

/// One provider that ran and failed, as a caller may see it: never its key, a billing URL or
/// an account identifier.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Cause {
    pub provider: &'static str,
    pub code: ErrorKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub message: String,
}

/// An operation whose only supporting route is one that users must enable themselves.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct OptInRefusal {
    pub platform: Platform,
    pub route: &'static str,
    /// The commands that enable the route, in order.
    pub enable_steps: Vec<String>,
    /// What enabling the route risks.
    pub risk: &'static str,
}

/// The `error` of a failed command.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ErrorReport {
    code: ErrorKind,
    exit_code: u8,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    causes: Vec<Cause>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    opt_in: Option<OptInRefusal>,
}

impl ErrorReport {
    /// A failure with `code` and `message`, which keeps one line of at most 500 characters.
    #[must_use]
    pub fn new(code: ErrorKind, message: &str) -> Self {
        Self {
            code,
            exit_code: code.exit_code(),
            message: message
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(MESSAGE_MAX_CHARS)
                .collect(),
            hint: None,
            causes: Vec::new(),
            opt_in: None,
        }
    }

    /// The same failure with `hint`, the next step a caller can take.
    #[must_use]
    pub fn with_hint(self, hint: impl Into<String>) -> Self {
        Self {
            hint: Some(hint.into()),
            ..self
        }
    }

    /// The same failure with the providers that ran and failed.
    #[must_use]
    pub fn with_causes(self, causes: Vec<Cause>) -> Self {
        Self { causes, ..self }
    }

    /// The same failure as the refusal of an opt-in route.
    #[must_use]
    pub fn with_opt_in(self, opt_in: OptInRefusal) -> Self {
        Self {
            opt_in: Some(opt_in),
            ..self
        }
    }

    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        self.exit_code
    }
}

#[cfg(test)]
mod tests {
    use super::ErrorReport;
    use crate::types::ErrorKind;

    #[test]
    fn a_failure_message_keeps_one_line_of_at_most_five_hundred_characters() {
        let report = ErrorReport::new(
            ErrorKind::Runtime,
            &format!("first\nsecond {}", "界".repeat(600)),
        );
        let message = serde_json::to_value(&report).expect("report JSON")["message"]
            .as_str()
            .map(ToOwned::to_owned)
            .expect("message");

        assert_eq!(
            (
                message.chars().count(),
                message.starts_with("first second 界"),
                message.contains('\n')
            ),
            (500, true, false)
        );
    }
}
