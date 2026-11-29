//! The failure object every command prints: its code, the family and exit code the code
//! belongs to, and what the caller can act on.

use serde::{Serialize, Serializer};

use super::{AttemptErrorKind, Platform};

/// The most characters a failure message keeps, so the failure payload stays within its bound.
const MESSAGE_MAX_CHARS: usize = 500;

/// What ended a command, specific enough for a caller to branch on. Each code belongs to one
/// family, and each family has one exit code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorCode {
    Argument,
    Config,
    OptInDisabled,
    BrowserNotReady,
    Auth,
    RateLimited,
    QuotaExhausted,
    NotFound,
    UpstreamRejected,
    Network,
    Timeout,
    ProfileBusy,
    Runtime,
    ThinContent,
    EmptyContent,
    NoCaptions,
    FilteredOrTruncated,
}

/// The family of a code: when it happens and what kind of thing failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeFamily {
    /// The arguments cannot run, before any request.
    Argument,
    /// The configuration, an opt-in route or the browser keeps the command from running,
    /// before any request.
    Configuration,
    /// A provider or the way to it failed.
    Transport,
    /// A provider answered, but not with content the command can deliver.
    Content,
}

impl CodeFamily {
    #[must_use]
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Argument => 2,
            Self::Configuration => 3,
            Self::Transport => 4,
            Self::Content => 5,
        }
    }
}

impl ErrorCode {
    pub const ALL: [Self; 17] = [
        Self::Argument,
        Self::Config,
        Self::OptInDisabled,
        Self::BrowserNotReady,
        Self::Auth,
        Self::RateLimited,
        Self::QuotaExhausted,
        Self::NotFound,
        Self::UpstreamRejected,
        Self::Network,
        Self::Timeout,
        Self::ProfileBusy,
        Self::Runtime,
        Self::ThinContent,
        Self::EmptyContent,
        Self::NoCaptions,
        Self::FilteredOrTruncated,
    ];

    /// The code named `name`, or `None` when no code has that name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == name)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Argument => "argument",
            Self::Config => "config",
            Self::OptInDisabled => "opt_in_disabled",
            Self::BrowserNotReady => "browser_not_ready",
            Self::Auth => "auth",
            Self::RateLimited => "rate_limited",
            Self::QuotaExhausted => "quota_exhausted",
            Self::NotFound => "not_found",
            Self::UpstreamRejected => "upstream_rejected",
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::ProfileBusy => "profile_busy",
            Self::Runtime => "runtime",
            Self::ThinContent => "thin_content",
            Self::EmptyContent => "empty_content",
            Self::NoCaptions => "no_captions",
            Self::FilteredOrTruncated => "filtered_or_truncated",
        }
    }

    #[must_use]
    pub const fn family(self) -> CodeFamily {
        match self {
            Self::Argument => CodeFamily::Argument,
            Self::Config | Self::OptInDisabled | Self::BrowserNotReady => CodeFamily::Configuration,
            Self::Auth
            | Self::RateLimited
            | Self::QuotaExhausted
            | Self::NotFound
            | Self::UpstreamRejected
            | Self::Network
            | Self::Timeout
            | Self::ProfileBusy
            | Self::Runtime => CodeFamily::Transport,
            Self::ThinContent
            | Self::EmptyContent
            | Self::NoCaptions
            | Self::FilteredOrTruncated => CodeFamily::Content,
        }
    }

    #[must_use]
    pub const fn exit_code(self) -> u8 {
        self.family().exit_code()
    }
}

impl From<AttemptErrorKind> for ErrorCode {
    fn from(kind: AttemptErrorKind) -> Self {
        match kind {
            AttemptErrorKind::Auth => Self::Auth,
            AttemptErrorKind::RateLimited => Self::RateLimited,
            AttemptErrorKind::QuotaExhausted => Self::QuotaExhausted,
            AttemptErrorKind::NotFound => Self::NotFound,
            AttemptErrorKind::UpstreamRejected => Self::UpstreamRejected,
            AttemptErrorKind::Network => Self::Network,
            AttemptErrorKind::Timeout => Self::Timeout,
            AttemptErrorKind::ProfileBusy => Self::ProfileBusy,
            AttemptErrorKind::Runtime => Self::Runtime,
            AttemptErrorKind::ThinContent => Self::ThinContent,
            AttemptErrorKind::EmptyContent => Self::EmptyContent,
            AttemptErrorKind::NoCaptions => Self::NoCaptions,
            AttemptErrorKind::FilteredOrTruncated => Self::FilteredOrTruncated,
        }
    }
}

impl Serialize for ErrorCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// One provider that ran and failed, as a caller may see it: never its key, a billing URL or
/// an account identifier.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Cause {
    pub provider: &'static str,
    pub code: ErrorCode,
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
    code: ErrorCode,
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
    pub fn new(code: ErrorCode, message: &str) -> Self {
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
    use super::{ErrorCode, ErrorReport};

    #[test]
    fn every_code_parses_back_from_its_name_and_no_other_name_parses() {
        assert_eq!(
            (
                ErrorCode::ALL.map(|code| ErrorCode::parse(code.as_str())),
                ErrorCode::parse("parameter"),
            ),
            (ErrorCode::ALL.map(Some), None)
        );
    }

    #[test]
    fn a_failure_message_keeps_one_line_of_at_most_five_hundred_characters() {
        let report = ErrorReport::new(
            ErrorCode::Runtime,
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
