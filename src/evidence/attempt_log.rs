use serde::Serialize;
use serde_json::Value;

use crate::attempt_trace;
use crate::config::LogLevel;
use crate::types::{AttemptDisposition, AttemptTarget, ProviderAttempt};

/// The stderr attempt log of one retrieval command's attempt chain at `level`: nothing, the
/// summary line, or the summary line followed by one line per attempt.
pub(crate) fn render(level: LogLevel, attempts: &[ProviderAttempt]) -> Option<String> {
    if level == LogLevel::Off {
        return None;
    }

    let mut summary = serde_json::Map::new();
    summary.insert("total".into(), attempts.len().into());
    // The log names each failed provider's code without its message, which only the result
    // carries.
    summary.insert(
        "failed".into(),
        attempt_trace::causes(attempts)
            .into_iter()
            .map(|cause| (cause.provider.to_owned(), cause.code.as_str().into()))
            .collect::<serde_json::Map<_, _>>()
            .into(),
    );
    summary.insert(
        "retry".into(),
        Value::Bool(attempts.iter().any(|attempt| attempt.retry_count > 0)),
    );
    summary.insert(
        "credential_rotation".into(),
        Value::Bool(attempts.iter().any(|attempt| attempt.rotation_count > 0)),
    );
    summary.insert(
        "fallback".into(),
        Value::Bool(attempt_trace::fallback_occurred(attempts)),
    );

    let mut lines = vec![format!(
        "forager attempts: {}",
        Value::Object(summary.clone())
    )];
    if level == LogLevel::Attempts {
        lines.extend(attempts.iter().map(|attempt| {
            format!(
                "forager attempt: {}",
                serde_json::to_string(&SafeAttempt::from(attempt))
                    .expect("safe attempt fields are serializable")
            )
        }));
    }
    Some(lines.join("\n"))
}

#[derive(Serialize)]
struct SafeAttempt {
    provider: &'static str,
    #[serde(flatten)]
    target: AttemptTarget,
    disposition: AttemptDisposition,
    error_kind: Option<&'static str>,
    http_status: Option<u16>,
    duration_ms: u64,
    credential_index: usize,
    retry_count: usize,
    rotation_count: usize,
    anonymous: bool,
    transport: Option<&'static str>,
}

impl From<&ProviderAttempt> for SafeAttempt {
    fn from(attempt: &ProviderAttempt) -> Self {
        Self {
            provider: attempt.provider,
            target: attempt.target,
            disposition: attempt.disposition,
            error_kind: attempt
                .error_kind
                .map(crate::types::AttemptErrorKind::as_str),
            http_status: attempt.http_status,
            duration_ms: attempt.duration_ms,
            credential_index: attempt.credential_index,
            retry_count: attempt.retry_count,
            rotation_count: attempt.rotation_count,
            anonymous: attempt.anonymous,
            transport: attempt.transport,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::LogLevel;
    use crate::types::{AttemptDisposition, AttemptErrorKind, AttemptTarget, ProviderAttempt};

    use super::render;

    #[test]
    fn the_summary_line_precedes_one_line_per_attempt_only_at_the_attempts_level() {
        let attempts = [
            attempt(AttemptErrorKind::Network),
            ProviderAttempt {
                disposition: AttemptDisposition::Succeeded,
                error_kind: None,
                http_status: Some(200),
                ..attempt(AttemptErrorKind::Network)
            },
        ];
        let prefixes = [LogLevel::Off, LogLevel::Summary, LogLevel::Attempts].map(|level| {
            render(level, &attempts)
                .unwrap_or_default()
                .lines()
                .map(|line| {
                    if line.starts_with("forager attempts: ") {
                        "summary"
                    } else if line.starts_with("forager attempt: ") {
                        "attempt"
                    } else {
                        "other"
                    }
                })
                .collect::<Vec<_>>()
        });

        assert_eq!(
            prefixes,
            [
                vec![],
                vec!["summary"],
                vec!["summary", "attempt", "attempt"]
            ]
        );
    }

    #[test]
    fn summary_marks_same_provider_model_change_as_fallback() {
        let first = attempt(AttemptErrorKind::Runtime);
        let mut second = attempt(AttemptErrorKind::Network);
        second.model = Some("fallback-model".into());

        let output = render(LogLevel::Summary, &[first, second]).expect("summary projection");
        let summary: serde_json::Value = serde_json::from_str(
            output
                .strip_prefix("forager attempts: ")
                .expect("summary prefix"),
        )
        .expect("summary JSON");

        assert_eq!(&summary["fallback"], &serde_json::json!(true));
    }

    #[test]
    fn summary_does_not_mark_a_seam_transition_as_fallback() {
        let mut web_search = attempt(AttemptErrorKind::Runtime);
        web_search.provider = "tavily";
        web_search.target = AttemptTarget::seam("web_search");
        web_search.model = Some("web-search-model".into());
        let main_search = attempt(AttemptErrorKind::Network);

        let output =
            render(LogLevel::Summary, &[web_search, main_search]).expect("summary projection");
        let summary: serde_json::Value = serde_json::from_str(
            output
                .strip_prefix("forager attempts: ")
                .expect("summary prefix"),
        )
        .expect("summary JSON");

        assert_eq!(&summary["fallback"], &serde_json::json!(false));
    }

    #[test]
    fn the_attempts_level_projects_only_safe_attempt_fields() {
        let mut first = attempt(AttemptErrorKind::Auth);
        first.message = "credential-canary at https://example.test/?token=url-secret".into();
        first.model = Some("model-canary".into());
        first.endpoint_host = Some("endpoint-canary.example".into());
        first.rotation_count = 1;
        let mut second = attempt(AttemptErrorKind::Network);
        second.provider = "fallback";
        second.retry_count = 1;

        let output = render(LogLevel::Attempts, &[first, second]).expect("attempts projection");
        let mut lines = output.lines();
        let summary: serde_json::Value = serde_json::from_str(
            lines
                .next()
                .expect("summary")
                .strip_prefix("forager attempts: ")
                .expect("summary prefix"),
        )
        .expect("summary JSON");
        let detail = lines
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(
                    line.strip_prefix("forager attempt: ")
                        .expect("attempt prefix"),
                )
                .expect("attempt JSON")
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (
                &summary["total"],
                &summary["failed"],
                &summary["retry"],
                &summary["credential_rotation"],
                &summary["fallback"],
            ),
            (
                &serde_json::json!(2),
                &serde_json::json!({"fixture": "auth", "fallback": "network"}),
                &serde_json::json!(true),
                &serde_json::json!(true),
                &serde_json::json!(true),
            )
        );
        assert_eq!(
            detail[0]
                .as_object()
                .expect("attempt object")
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>(),
            [
                "anonymous",
                "credential_index",
                "disposition",
                "duration_ms",
                "error_kind",
                "http_status",
                "provider",
                "retry_count",
                "rotation_count",
                "seam",
                "transport",
            ]
            .into_iter()
            .collect()
        );
        for canary in [
            "credential-canary",
            "model-canary",
            "endpoint-canary",
            "url-secret",
        ] {
            assert!(!output.contains(canary), "the attempt log leaked {canary}");
        }
    }

    fn attempt(kind: AttemptErrorKind) -> ProviderAttempt {
        ProviderAttempt {
            provider: "fixture",
            target: AttemptTarget::seam("main_search"),
            disposition: AttemptDisposition::Failed,
            error_kind: Some(kind),
            http_status: Some(503),
            duration_ms: 12,
            credential_index: 0,
            retry_count: 0,
            rotation_count: 0,
            anonymous: false,
            message: "failure".into(),
            model: Some("model".into()),
            transport: Some("sse"),
            endpoint_host: Some("example.test".into()),
        }
    }
}
