use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::ProviderAttempt;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// A terminal command error, including failures detected before provider execution. Its name
/// is the error code a caller branches on.
pub enum ErrorKind {
    /// Arguments forager rejected before any request.
    Argument,
    /// A configuration that cannot be loaded, saved or used.
    Config,
    /// The only routes that could serve the request are opt-in and off.
    OptInDisabled,
    /// The Managed Browser a browser route needs is not ready.
    BrowserNotReady,
    Auth,
    RateLimited,
    QuotaExhausted,
    /// The target does not exist: its domain does not resolve, or it answered 404 or 410.
    NotFound,
    /// The provider refused the request or reported that it could not read the target.
    UpstreamRejected,
    Network,
    Timeout,
    /// Another forager process holds the Browser Profile.
    ProfileBusy,
    Runtime,
    /// The body is too short or too repetitive to be the page.
    ThinContent,
    /// The item has none of the content the request reads.
    EmptyContent,
    /// The video has no captions the request can use.
    NoCaptions,
    /// A model withheld or cut its answer, or every result was filtered out.
    FilteredOrTruncated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// The family of a terminal error, which alone chooses the exit code.
pub enum ErrorFamily {
    Argument,
    Configuration,
    Transport,
    Content,
}

impl ErrorFamily {
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Argument => 2,
            Self::Configuration => 3,
            Self::Transport => 4,
            Self::Content => 5,
        }
    }
}

impl ErrorKind {
    #[must_use]
    pub fn family(self) -> ErrorFamily {
        match self {
            Self::Argument => ErrorFamily::Argument,
            Self::Config | Self::OptInDisabled | Self::BrowserNotReady => {
                ErrorFamily::Configuration
            }
            Self::Auth
            | Self::RateLimited
            | Self::QuotaExhausted
            | Self::NotFound
            | Self::UpstreamRejected
            | Self::Network
            | Self::Timeout
            | Self::ProfileBusy
            | Self::Runtime => ErrorFamily::Transport,
            Self::ThinContent
            | Self::EmptyContent
            | Self::NoCaptions
            | Self::FilteredOrTruncated => ErrorFamily::Content,
        }
    }

    #[must_use]
    pub fn exit_code(self) -> u8 {
        self.family().exit_code()
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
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
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// A provider-attempt failure category: the error kinds of the transport and content families.
///
/// This domain excludes the argument and configuration kinds, which no attempt can result in.
pub enum AttemptErrorKind {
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

impl AttemptErrorKind {
    pub(crate) fn is_retryable(self) -> bool {
        matches!(self, Self::Timeout | Self::Network)
    }

    pub(crate) fn rotates_credential(self) -> bool {
        matches!(self, Self::RateLimited | Self::QuotaExhausted)
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        ErrorKind::from(self).as_str()
    }
}

impl From<AttemptErrorKind> for ErrorKind {
    fn from(value: AttemptErrorKind) -> Self {
        match value {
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

#[derive(Debug, Error)]
#[error("{message}")]
/// A terminal provider failure with the attempts that led to it.
pub struct ProviderError {
    pub kind: AttemptErrorKind,
    pub message: String,
    pub attempts: Vec<ProviderAttempt>,
    pub diagnostic: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{AttemptErrorKind, ErrorFamily, ErrorKind};

    /// Each code with its family and its exit code.
    const CODES: [(ErrorKind, &str, ErrorFamily, u8); 17] = [
        (ErrorKind::Argument, "argument", ErrorFamily::Argument, 2),
        (ErrorKind::Config, "config", ErrorFamily::Configuration, 3),
        (
            ErrorKind::OptInDisabled,
            "opt_in_disabled",
            ErrorFamily::Configuration,
            3,
        ),
        (
            ErrorKind::BrowserNotReady,
            "browser_not_ready",
            ErrorFamily::Configuration,
            3,
        ),
        (ErrorKind::Auth, "auth", ErrorFamily::Transport, 4),
        (
            ErrorKind::RateLimited,
            "rate_limited",
            ErrorFamily::Transport,
            4,
        ),
        (
            ErrorKind::QuotaExhausted,
            "quota_exhausted",
            ErrorFamily::Transport,
            4,
        ),
        (ErrorKind::NotFound, "not_found", ErrorFamily::Transport, 4),
        (
            ErrorKind::UpstreamRejected,
            "upstream_rejected",
            ErrorFamily::Transport,
            4,
        ),
        (ErrorKind::Network, "network", ErrorFamily::Transport, 4),
        (ErrorKind::Timeout, "timeout", ErrorFamily::Transport, 4),
        (
            ErrorKind::ProfileBusy,
            "profile_busy",
            ErrorFamily::Transport,
            4,
        ),
        (ErrorKind::Runtime, "runtime", ErrorFamily::Transport, 4),
        (
            ErrorKind::ThinContent,
            "thin_content",
            ErrorFamily::Content,
            5,
        ),
        (
            ErrorKind::EmptyContent,
            "empty_content",
            ErrorFamily::Content,
            5,
        ),
        (
            ErrorKind::NoCaptions,
            "no_captions",
            ErrorFamily::Content,
            5,
        ),
        (
            ErrorKind::FilteredOrTruncated,
            "filtered_or_truncated",
            ErrorFamily::Content,
            5,
        ),
    ];

    const ATTEMPT_KINDS: [AttemptErrorKind; 13] = [
        AttemptErrorKind::Auth,
        AttemptErrorKind::RateLimited,
        AttemptErrorKind::QuotaExhausted,
        AttemptErrorKind::NotFound,
        AttemptErrorKind::UpstreamRejected,
        AttemptErrorKind::Network,
        AttemptErrorKind::Timeout,
        AttemptErrorKind::ProfileBusy,
        AttemptErrorKind::Runtime,
        AttemptErrorKind::ThinContent,
        AttemptErrorKind::EmptyContent,
        AttemptErrorKind::NoCaptions,
        AttemptErrorKind::FilteredOrTruncated,
    ];

    #[test]
    fn each_code_has_its_family_and_exit_code() {
        for (kind, code, family, exit_code) in CODES {
            assert_eq!(
                (
                    kind.as_str(),
                    serde_json::to_value(kind).expect("serialize error kind"),
                    kind.family(),
                    kind.exit_code(),
                ),
                (code, Value::String(code.to_owned()), family, exit_code),
                "kind={kind:?}"
            );
        }
    }

    #[test]
    fn an_attempt_kind_is_the_transport_or_content_code_of_the_same_name() {
        for attempt in ATTEMPT_KINDS {
            let kind = ErrorKind::from(attempt);
            assert_eq!(
                (
                    attempt.as_str(),
                    serde_json::to_value(attempt).expect("serialize attempt error kind"),
                    matches!(kind.family(), ErrorFamily::Transport | ErrorFamily::Content),
                ),
                (kind.as_str(), Value::String(kind.as_str().to_owned()), true),
                "attempt={attempt:?}"
            );
        }
    }

    #[test]
    fn only_a_network_error_or_a_timeout_retries_and_only_a_limit_rotates_the_key() {
        let retried = ATTEMPT_KINDS
            .into_iter()
            .filter(|kind| kind.is_retryable())
            .collect::<Vec<_>>();
        let rotating = ATTEMPT_KINDS
            .into_iter()
            .filter(|kind| kind.rotates_credential())
            .collect::<Vec<_>>();

        assert_eq!(
            (retried, rotating),
            (
                vec![AttemptErrorKind::Network, AttemptErrorKind::Timeout],
                vec![
                    AttemptErrorKind::RateLimited,
                    AttemptErrorKind::QuotaExhausted
                ],
            )
        );
    }
}
