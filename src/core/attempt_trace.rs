//! Derived facts over a provider attempt chain.
//!
//! This module is the single owner of every read-only fact derived from a
//! `&[ProviderAttempt]` chain: cross-provider terminal attribution
//! ([`terminal_attempt`]), successful-provider extraction
//! ([`successful_provider`]), the fallback definition
//! ([`fallback_occurred`]), and the causes a failure lists
//! ([`causes`]). Consumers — the Search Result Journal, the
//! stderr attempt log, and exit-code attribution — read projections from here
//! instead of re-interpreting the raw chain.

use std::collections::{BTreeMap, HashSet};

use crate::types::{AttemptDisposition, AttemptErrorKind, Cause, ErrorCode, ProviderAttempt};

/// Returns the terminal attempt for cross-provider attribution: the final
/// failed attempt per provider, then the maximum by
/// `(error_priority, chain index)` so a later provider wins on kind ties.
pub(crate) fn terminal_attempt(attempts: &[ProviderAttempt]) -> Option<&ProviderAttempt> {
    let mut final_providers = HashSet::new();
    attempts
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, attempt)| final_providers.insert(attempt.provider))
        .filter(|(_, attempt)| attempt.disposition == AttemptDisposition::Failed)
        .filter_map(|(index, attempt)| attempt.error_kind.map(|kind| (index, attempt, kind)))
        .max_by_key(|(index, _, kind)| (error_priority(*kind), *index))
        .map(|(_, attempt, _)| attempt)
}

// A provider's definitive judgement about the target (that it does not exist, or that the
// provider refused it or could not read it) ranks above every content judgement and every
// generic runtime error, and content judgements rank above the other transport kinds.
// The match stays exhaustive on purpose: adding an AttemptErrorKind variant must force a
// compile-time decision about its attribution priority.
fn error_priority(kind: AttemptErrorKind) -> u8 {
    match kind {
        AttemptErrorKind::Network => 0,
        AttemptErrorKind::Timeout => 1,
        AttemptErrorKind::RateLimited => 2,
        AttemptErrorKind::QuotaExhausted => 3,
        AttemptErrorKind::Auth => 4,
        AttemptErrorKind::ProfileBusy => 5,
        AttemptErrorKind::Runtime => 6,
        AttemptErrorKind::ThinContent => 7,
        AttemptErrorKind::EmptyContent => 8,
        AttemptErrorKind::NoCaptions => 9,
        AttemptErrorKind::FilteredOrTruncated => 10,
        AttemptErrorKind::UpstreamRejected => 11,
        AttemptErrorKind::NotFound => 12,
    }
}

/// Returns the provider of the last successful attempt within `seam`, or
/// `None` when the seam recorded no success.
pub(crate) fn successful_provider(
    attempts: &[ProviderAttempt],
    seam: &str,
) -> Option<&'static str> {
    attempts
        .iter()
        .rev()
        .find(|attempt| {
            attempt.target.seam_name() == Some(seam)
                && attempt.disposition == AttemptDisposition::Succeeded
        })
        .map(|attempt| attempt.provider)
}

/// Returns whether a fallback occurred: the `(provider, model)` identity
/// changed within the same [`AttemptTarget`](crate::types::AttemptTarget), so a
/// same-provider model switch counts and a move to another seam does not.
///
/// This is forager's one definition of a fallback; the stderr attempt log
/// reports it as its `fallback` field.
pub(crate) fn fallback_occurred(attempts: &[ProviderAttempt]) -> bool {
    let mut identity_by_target = BTreeMap::new();
    for attempt in attempts {
        let identity = (attempt.provider, attempt.model.as_deref());
        if let Some(first_identity) = identity_by_target.get(&attempt.target) {
            if *first_identity != identity {
                return true;
            }
        } else {
            identity_by_target.insert(attempt.target, identity);
        }
    }
    false
}

/// The most causes a failure lists, the most characters each cause's message keeps, and the
/// most bytes the causes take together, so the failure payload stays within its bound.
const MAX_CAUSES: usize = 8;
const CAUSE_MESSAGE_MAX_CHARS: usize = 100;
const CAUSES_MAX_BYTES: usize = 2048;

/// One cause per provider that ran and failed, from its final attempt, in the order the
/// providers first ran, as many as fit the causes' bound. A cause is a safe projection: its
/// message never carries a URL, such as a billing page, or a token shaped like an account
/// identifier or a key.
pub(crate) fn causes(attempts: &[ProviderAttempt]) -> Vec<Cause> {
    let mut providers = Vec::new();
    for attempt in attempts {
        if !providers.contains(&attempt.provider) {
            providers.push(attempt.provider);
        }
    }
    providers
        .into_iter()
        .filter_map(|provider| {
            let last = attempts
                .iter()
                .rev()
                .find(|attempt| attempt.provider == provider)?;
            let kind = last
                .error_kind
                .filter(|_| last.disposition == AttemptDisposition::Failed)?;
            Some(Cause {
                provider,
                code: ErrorCode::from(kind),
                http_status: last.http_status,
                message: safe_message(&last.message),
            })
        })
        .take(MAX_CAUSES)
        .scan(0, |bytes, cause| {
            *bytes += serde_json::to_string(&cause).map_or(usize::MAX, |encoded| encoded.len() + 1);
            (*bytes <= CAUSES_MAX_BYTES).then_some(cause)
        })
        .collect()
}

fn safe_message(message: &str) -> String {
    let words = message
        .split_whitespace()
        .filter(|word| !unsafe_word(word))
        .collect::<Vec<_>>()
        .join(" ");
    let mut kept = words
        .chars()
        .take(CAUSE_MESSAGE_MAX_CHARS)
        .collect::<String>();
    if words.chars().count() > CAUSE_MESSAGE_MAX_CHARS {
        kept.push('…');
    }
    kept
}

/// Whether a word of a provider's message is a URL or a token shaped like an identifier: at
/// least 16 characters of letters, digits and dashes, among them digits and letters both.
fn unsafe_word(word: &str) -> bool {
    let word = word.trim_matches(|character: char| !character.is_alphanumeric());
    if word.contains("://") || word.starts_with("www.") {
        return true;
    }
    word.len() >= 16
        && word
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        && word.chars().any(|character| character.is_ascii_digit())
        && word
            .chars()
            .any(|character| character.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::{causes, fallback_occurred, successful_provider, terminal_attempt};
    use crate::types::{AttemptDisposition, AttemptErrorKind, AttemptTarget, ProviderAttempt};

    /// Every kind, lowest attribution priority first.
    const ALL_KINDS: [AttemptErrorKind; 13] = [
        AttemptErrorKind::Network,
        AttemptErrorKind::Timeout,
        AttemptErrorKind::RateLimited,
        AttemptErrorKind::QuotaExhausted,
        AttemptErrorKind::Auth,
        AttemptErrorKind::ProfileBusy,
        AttemptErrorKind::Runtime,
        AttemptErrorKind::ThinContent,
        AttemptErrorKind::EmptyContent,
        AttemptErrorKind::NoCaptions,
        AttemptErrorKind::FilteredOrTruncated,
        AttemptErrorKind::UpstreamRejected,
        AttemptErrorKind::NotFound,
    ];

    fn attempt(provider: &'static str, kind: AttemptErrorKind) -> ProviderAttempt {
        ProviderAttempt {
            provider,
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

    fn succeeded(provider: &'static str, seam: &'static str) -> ProviderAttempt {
        let mut attempt = attempt(provider, AttemptErrorKind::Network);
        attempt.target = AttemptTarget::seam(seam);
        attempt.disposition = AttemptDisposition::Succeeded;
        attempt.error_kind = None;
        attempt
    }

    #[test]
    fn terminal_attempt_exhausts_final_kind_pairs_and_ignores_history() {
        for first in ALL_KINDS {
            for second in ALL_KINDS {
                let expected = ALL_KINDS
                    .iter()
                    .rposition(|kind| *kind == first || *kind == second)
                    .map(|index| ALL_KINDS[index])
                    .expect("pair contains a specified kind");
                assert_eq!(
                    terminal_attempt(&[
                        attempt("tavily", AttemptErrorKind::NotFound),
                        attempt("tavily", first),
                        attempt("jina", AttemptErrorKind::NotFound),
                        attempt("jina", second),
                    ])
                    .and_then(|attempt| attempt.error_kind),
                    Some(expected),
                    "first={first:?}, second={second:?}"
                );
            }
        }
    }

    #[test]
    fn a_judgement_about_the_target_outranks_thin_content_and_a_runtime_error() {
        for judgement in [
            AttemptErrorKind::UpstreamRejected,
            AttemptErrorKind::NotFound,
        ] {
            let attempts = [
                attempt("firecrawl", AttemptErrorKind::Runtime),
                attempt("jina", judgement),
                attempt("tavily", AttemptErrorKind::ThinContent),
            ];

            assert_eq!(
                terminal_attempt(&attempts).map(|attempt| (attempt.provider, attempt.error_kind)),
                Some(("jina", Some(judgement)))
            );
        }
    }

    #[test]
    fn a_content_judgement_still_outranks_a_limit_or_a_rejected_key() {
        for transport in [
            AttemptErrorKind::Auth,
            AttemptErrorKind::QuotaExhausted,
            AttemptErrorKind::RateLimited,
            AttemptErrorKind::Network,
            AttemptErrorKind::Timeout,
        ] {
            let attempts = [
                attempt("firecrawl", AttemptErrorKind::ThinContent),
                attempt("jina", transport),
            ];

            assert_eq!(
                terminal_attempt(&attempts).map(|attempt| attempt.provider),
                Some("firecrawl"),
                "transport={transport:?}"
            );
        }
    }

    #[test]
    fn terminal_attempt_uses_the_later_provider_when_kinds_match() {
        let mut first = attempt("xai", AttemptErrorKind::Auth);
        first.message = "first".into();
        let mut second = attempt("tavily", AttemptErrorKind::Auth);
        second.message = "second".into();
        let attempts = vec![first, second];

        assert_eq!(
            terminal_attempt(&attempts).map(|attempt| attempt.message.as_str()),
            Some("second")
        );
    }

    #[test]
    fn successful_provider_returns_the_last_success_within_the_seam() {
        let failed = attempt("tavily", AttemptErrorKind::Network);
        let first_success = succeeded("exa", "main_search");
        let last_success = succeeded("jina", "main_search");

        assert_eq!(
            successful_provider(&[failed, first_success, last_success], "main_search"),
            Some("jina")
        );
    }

    #[test]
    fn successful_provider_ignores_successes_in_other_seams() {
        let success = succeeded("exa", "docs_search");

        assert_eq!(successful_provider(&[success], "main_search"), None);
    }

    #[test]
    fn successful_provider_returns_none_when_the_seam_has_no_success() {
        let failed = attempt("tavily", AttemptErrorKind::Network);

        assert_eq!(successful_provider(&[failed], "main_search"), None);
    }

    #[test]
    fn fallback_occurred_detects_a_same_target_model_change() {
        let first = attempt("fixture", AttemptErrorKind::Runtime);
        let mut second = attempt("fixture", AttemptErrorKind::Network);
        second.model = Some("fallback-model".into());

        assert!(fallback_occurred(&[first, second]));
    }

    #[test]
    fn fallback_occurred_ignores_a_seam_transition() {
        let mut web_search = attempt("tavily", AttemptErrorKind::Runtime);
        web_search.target = AttemptTarget::seam("web_search");
        web_search.model = Some("web-search-model".into());
        let main_search = attempt("fixture", AttemptErrorKind::Network);

        assert!(!fallback_occurred(&[web_search, main_search]));
    }

    #[test]
    fn a_cause_names_each_provider_whose_final_attempt_failed_once_in_the_order_they_ran() {
        let mut jina_retry = attempt("jina", AttemptErrorKind::Network);
        jina_retry.http_status = None;
        let mut jina = attempt("jina", AttemptErrorKind::UpstreamRejected);
        jina.http_status = Some(422);
        jina.message = "Domain could not be resolved".into();
        let mut skipped = attempt("firecrawl", AttemptErrorKind::Runtime);
        skipped.disposition = AttemptDisposition::Skipped;
        let mut tavily = attempt("tavily", AttemptErrorKind::ThinContent);
        tavily.http_status = None;
        tavily.message = "extract returned no content".into();
        let attempts = [
            jina_retry,
            attempt("exa", AttemptErrorKind::Auth),
            succeeded("exa", "main_search"),
            jina,
            skipped,
            tavily,
        ];

        assert_eq!(
            serde_json::to_value(causes(&attempts)).expect("causes JSON"),
            serde_json::json!([
                {"provider": "jina", "code": "upstream_rejected", "http_status": 422, "message": "Domain could not be resolved"},
                {"provider": "tavily", "code": "thin_content", "message": "extract returned no content"},
            ])
        );
    }

    #[test]
    fn a_cause_holds_no_billing_url_account_identifier_or_key() {
        let mut quota = attempt("openai", AttemptErrorKind::QuotaExhausted);
        quota.message = "You exceeded your quota for team 3f2a9c1e-8b7d-4e6f-a5c4-1b2d3e4f5a6b; \
                         see https://platform.openai.com/account/billing (key sk-proj9f8e7d6c5b4a3f2e1d)"
            .into();

        let message = causes(&[quota]).remove(0).message;

        assert_eq!(message, "You exceeded your quota for team see (key");
    }

    #[test]
    fn causes_stay_within_eight_providers_of_short_messages_and_two_kib() {
        let providers = ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"];
        let listed = ["a long failure ", "界"].map(|word| {
            let attempts = providers
                .into_iter()
                .map(|provider| ProviderAttempt {
                    message: word.repeat(400),
                    ..attempt(provider, AttemptErrorKind::Network)
                })
                .collect::<Vec<_>>();
            let causes = causes(&attempts);
            (
                causes.len(),
                causes
                    .iter()
                    .map(|cause| cause.message.chars().count())
                    .max(),
                serde_json::to_string(&causes).expect("causes JSON").len() <= 2048,
            )
        });

        assert_eq!(listed, [(8, Some(101), true), (5, Some(101), true)]);
    }
}
