use forager::app::{AppError, CommandOutput, Presentation, ProviderError, SearchFailure};
use forager::types::{
    AttemptDisposition, AttemptErrorKind, AttemptTarget, Capability, CapabilityGap, DeliveredDoc,
    ErrorKind, ErrorReport, FetchResult, JournalOutcome, OptInRefusal, Platform, ProviderAttempt,
    SearchCandidate, SearchOutcome, Source,
};
use serde_json::{Value, json};

use super::{
    FAILURE_PAYLOAD_TARGET_BYTES, Parsed, Rendered, Stdout, fit_failure_candidates, parse, render,
};

fn presentation(verbose: bool) -> Presentation {
    Presentation {
        verbose,
        attempt_log: None,
    }
}

fn attempt(provider: &'static str, kind: AttemptErrorKind) -> ProviderAttempt {
    ProviderAttempt {
        provider,
        target: AttemptTarget::seam("web_fetch"),
        disposition: AttemptDisposition::Failed,
        error_kind: Some(kind),
        http_status: Some(502),
        duration_ms: 0,
        credential_index: 0,
        retry_count: 0,
        rotation_count: 0,
        anonymous: false,
        message: "bad gateway".into(),
        model: None,
        transport: None,
        endpoint_host: None,
    }
}

fn fetched(diagnostic: Option<&str>) -> FetchResult {
    FetchResult {
        provider: "jina",
        url: "https://example.test/page".into(),
        title: None,
        final_url: None,
        doc: DeliveredDoc {
            path: "/cache/example.test-page-0a1b2c.md".into(),
            chars: 4,
            lines: 1,
            lead: Some("body".into()),
            outline: Vec::new(),
            outline_total: None,
        },
        attempts: vec![attempt("firecrawl", AttemptErrorKind::Network)],
        diagnostic: diagnostic.map(Into::into),
    }
}

fn fetch_failure(kind: AttemptErrorKind) -> ProviderError {
    ProviderError {
        kind,
        message: "every Web Fetch provider failed".into(),
        attempts: vec![attempt("jina", kind)],
        diagnostic: None,
    }
}

fn fetch(result: Result<FetchResult, ProviderError>, verbose: bool) -> Rendered {
    render(CommandOutput::Fetch {
        result,
        host: None,
        presentation: presentation(verbose),
    })
}

#[test]
fn a_success_is_ok_with_the_command_fields_and_exits_zero() {
    let rendered = fetch(Ok(fetched(None)), false);

    assert_eq!(
        (rendered.exit_code, rendered.json().clone()),
        (
            0,
            json!({
                "ok": true,
                "provider": "jina",
                "url": "https://example.test/page",
                "doc": {
                    "path": "/cache/example.test-page-0a1b2c.md",
                    "chars": 4,
                    "lines": 1,
                    "lead": "body"
                },
            })
        )
    );
}

#[test]
fn a_failure_is_one_error_object_with_its_code_exit_code_hint_and_causes() {
    let rendered = fetch(Err(fetch_failure(AttemptErrorKind::Timeout)), false);

    assert_eq!(
        (rendered.exit_code, rendered.json().clone()),
        (
            4,
            json!({
                "ok": false,
                "error": {
                    "code": "timeout",
                    "exit_code": 4,
                    "message": "every Web Fetch provider failed",
                    "hint": "retry with a longer `--timeout`",
                    "causes": [{
                        "provider": "jina",
                        "code": "timeout",
                        "http_status": 502,
                        "message": "bad gateway",
                    }],
                },
            })
        )
    );
}

#[test]
fn every_attempt_is_listed_on_a_success_or_a_failure_only_when_verbose() {
    let listed = [false, true].map(|verbose| {
        [
            fetch(Ok(fetched(None)), verbose),
            fetch(Err(fetch_failure(AttemptErrorKind::Network)), verbose),
        ]
        .map(|rendered| {
            rendered.json()["provider_attempts"]
                .as_array()
                .map(Vec::len)
        })
    });

    assert_eq!(listed, [[None, None], [Some(1), Some(1)]]);
}

#[test]
fn a_failure_exits_with_the_exit_code_its_error_reports() {
    let rendered = Rendered::failure(
        &ErrorReport::new(ErrorKind::OptInDisabled, "failed"),
        serde_json::Map::new(),
        Vec::new(),
    );

    assert_eq!(
        (
            rendered.json()["error"]["exit_code"].clone(),
            rendered.exit_code
        ),
        (json!(3), 3)
    );
}

#[test]
fn a_provider_failure_takes_its_code_and_exit_code_from_its_kind() {
    let codes = [AttemptErrorKind::NotFound, AttemptErrorKind::ThinContent].map(|kind| {
        let rendered = fetch(Err(fetch_failure(kind)), false);
        (
            rendered.json()["error"]["code"].clone(),
            rendered.json()["error"]["causes"][0]["code"].clone(),
            rendered.exit_code,
        )
    });

    assert_eq!(
        codes,
        [
            (json!("not_found"), json!("not_found"), 4),
            (json!("thin_content"), json!("thin_content"), 5),
        ]
    );
}

#[test]
fn an_auth_failure_hints_at_the_repair_its_route_kind_allows() {
    let hints = ["serpapi", "reddit_browser", "youtube_web"].map(|provider| {
        let failure = ProviderError {
            kind: AttemptErrorKind::Auth,
            message: "refused".into(),
            attempts: vec![attempt(provider, AttemptErrorKind::Auth)],
            diagnostic: None,
        };
        fetch(Err(failure), false).json()["error"]["hint"].clone()
    });

    assert_eq!(
        hints,
        [
            json!("run `forager doctor --provider serpapi` to check its keys"),
            json!(
                "ask the user to run `forager browser login reddit` and finish what the site asks"
            ),
            Value::Null,
        ]
    );
}

#[test]
fn an_absent_value_is_left_out_at_every_depth_while_empty_collections_and_false_stay() {
    let rendered = render(CommandOutput::Report {
        fields: json!({
            "providers": [{"provider": "exa", "configured": false, "message": null}],
            "checks": [],
            "health": null,
            "state": {"writable": false, "message": null},
        }),
        warnings: Vec::new(),
        failure: None,
    });

    assert_eq!(
        rendered.json().clone(),
        json!({
            "ok": true,
            "providers": [{"provider": "exa", "configured": false}],
            "checks": [],
            "state": {"writable": false},
        })
    );
}

impl Rendered {
    /// The JSON object this output prints; a text output fails the test.
    fn json(&self) -> &Value {
        match &self.stdout {
            Stdout::Json(object) => object,
            Stdout::Text(text) => panic!("the output is text, not JSON: {text}"),
        }
    }
}

/// What parsing `arguments` printed, as the parse outcome's kind and its JSON or text.
fn parsed(arguments: &[&str]) -> (&'static str, Value) {
    match parse(std::iter::once("forager").chain(arguments.iter().copied())) {
        Parsed::Run(_) => ("run", Value::Null),
        Parsed::Text(text) => ("text", Value::String(text)),
        Parsed::Failure(report) => (
            "failure",
            Rendered::failure(&report, serde_json::Map::new(), Vec::new())
                .json()
                .clone(),
        ),
    }
}

#[test]
fn every_refused_command_line_is_the_argument_failure_with_a_hint() {
    for arguments in [
        &["fetch", "https://example.test", "--bogus"][..],
        &["map", "https://example.test", "--max-depth", "9"],
        &["search"],
        &["platform", "hn", "unknown"],
    ] {
        let (kind, payload) = parsed(arguments);

        assert_eq!(
            (
                kind,
                &payload["ok"],
                &payload["error"]["code"],
                &payload["error"]["exit_code"],
                payload["error"]["message"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty() && !message.contains('\n')),
                payload["error"]["hint"].is_string(),
            ),
            (
                "failure",
                &json!(false),
                &json!("argument"),
                &json!(2),
                true,
                true
            ),
            "{arguments:?}: {payload}"
        );
    }
}

#[test]
fn an_argument_failure_says_what_is_wrong_and_names_the_help_of_the_command_it_reached() {
    let failures = [
        &["fetch"][..],
        &[
            "platform",
            "youtube",
            "fetch",
            "youtube:x",
            "--depth",
            "nope",
        ],
    ]
    .map(|arguments| {
        let (_, payload) = parsed(arguments);
        (
            payload["error"]["message"].clone(),
            payload["error"]["hint"].clone(),
        )
    });

    assert_eq!(
        failures,
        [
            (
                json!("the following required arguments were not provided: <URL>"),
                json!("run `forager fetch --help` for its arguments"),
            ),
            (
                json!(
                    "invalid value 'nope' for '--depth <DEPTH>' [possible values: metadata, abstract, full_text]"
                ),
                json!("run `forager platform youtube fetch --help` for its arguments"),
            ),
        ]
    );
}

#[test]
fn an_unknown_topic_is_the_argument_failure_that_lists_every_topic() {
    let (kind, payload) = parsed(&["skill", "show", "platforms/hn", "invented"]);
    let message = payload["error"]["message"].as_str().unwrap_or_default();
    let listed = message
        .split_once("expected one of: ")
        .map(|(_, topics)| topics.split(", ").collect::<Vec<_>>());

    assert_eq!(
        (
            kind,
            payload["error"]["code"].clone(),
            message.contains("`invented`"),
            listed,
        ),
        (
            "failure",
            json!("argument"),
            true,
            Some(vec![
                "direct-retrieval",
                "ordinary-search",
                "diagnostics",
                "feedback",
                "platforms/arxiv",
                "platforms/ssrn",
                "platforms/scholar",
                "platforms/xiaohongshu",
                "platforms/x",
                "platforms/hn",
                "platforms/youtube",
                "platforms/polymarket",
                "platforms/reddit",
            ]),
        ),
        "{payload}"
    );
}

#[test]
fn a_missing_subcommand_is_the_argument_failure_whose_hint_names_help() {
    let failures = [&[][..], &["platform"], &["platform", "youtube"]].map(|arguments| {
        let (kind, payload) = parsed(arguments);
        (
            kind,
            payload["error"]["code"].clone(),
            payload["error"]["hint"].clone(),
        )
    });

    assert_eq!(
        failures,
        [
            (
                "failure",
                json!("argument"),
                json!("run `forager --help` to list its subcommands")
            ),
            (
                "failure",
                json!("argument"),
                json!("run `forager platform --help` to list its subcommands")
            ),
            (
                "failure",
                json!("argument"),
                json!("run `forager platform youtube --help` to list its subcommands")
            ),
        ]
    );
}

#[test]
fn help_and_version_stay_text() {
    let outcomes = [
        &["--help"][..],
        &["-h"],
        &["--version"],
        &["platform", "hn", "--help"],
    ]
    .map(|arguments| {
        let (kind, text) = parsed(arguments);
        (
            kind,
            text.as_str().is_some_and(|text| text.contains("forager")),
        )
    });

    assert_eq!(outcomes, [("text", true); 4]);
}

#[test]
fn a_degradation_notice_is_a_warning_and_no_warnings_field_appears_without_one() {
    let warned = fetch(
        Ok(fetched(Some("content truncated at 4 MiB\nsecond notice"))),
        false,
    );
    let clean = fetch(Ok(fetched(None)), false);

    assert_eq!(
        (
            warned.json()["warnings"].clone(),
            clean.json().get("warnings"),
            warned.stderr,
        ),
        (
            json!(["content truncated at 4 MiB", "second notice"]),
            None,
            None
        )
    );
}

#[test]
fn the_attempt_log_alone_goes_to_standard_error() {
    let rendered = render(CommandOutput::Fetch {
        result: Ok(fetched(Some("notice"))),
        host: None,
        presentation: Presentation {
            verbose: false,
            attempt_log: Some("forager attempts: {}".into()),
        },
    });

    assert_eq!(
        (rendered.stderr.as_deref(), &rendered.json()["warnings"]),
        (Some("forager attempts: {}"), &json!(["notice"]))
    );
}

#[test]
fn an_opt_in_refusal_names_its_route_steps_and_risk_and_exits_three() {
    let error = AppError::OptIn {
        message: "only youtube_web serves it".into(),
        refusal: OptInRefusal {
            platform: Platform::Youtube,
            route: "youtube_web",
            enable_steps: vec![
                "forager config set platforms.youtube.order '[\"youtube_web\"]'".into(),
            ],
            risk: "a temporary block of your egress IP",
        },
    };

    let rendered = Rendered::failure(&error.report(), serde_json::Map::new(), Vec::new());
    let mut reported = rendered.json()["error"].clone();
    let hint = reported
        .as_object_mut()
        .and_then(|error| error.remove("hint"));

    assert_eq!(
        (rendered.exit_code, reported, hint.is_some()),
        (
            3,
            json!({
                "code": "opt_in_disabled",
                "exit_code": 3,
                "message": "only youtube_web serves it",
                "causes": [],
                "platform": "youtube",
                "route": "youtube_web",
                "enable_steps": ["forager config set platforms.youtube.order '[\"youtube_web\"]'"],
                "risk": "a temporary block of your egress IP",
            }),
            true
        )
    );
}

#[test]
fn a_doctor_report_that_failed_keeps_its_fields_beside_the_standard_error() {
    let rendered = render(CommandOutput::Report {
        fields: json!({"mode": "shallow", "providers": []}),
        warnings: Vec::new(),
        failure: Some(
            ErrorReport::new(
                ErrorKind::Network,
                "configured providers did not answer: exa",
            )
            .with_hint("run `forager doctor --provider exa` for its detail"),
        ),
    });

    assert_eq!(
        (rendered.exit_code, rendered.json().clone()),
        (
            4,
            json!({
                "ok": false,
                "mode": "shallow",
                "providers": [],
                "error": {
                    "code": "network",
                    "exit_code": 4,
                    "message": "configured providers did not answer: exa",
                    "hint": "run `forager doctor --provider exa` for its detail",
                    "causes": [],
                },
            })
        )
    );
}

fn answered() -> SearchOutcome {
    SearchOutcome {
        provider: "xai",
        answer: "answer".into(),
        sources: vec![Source::new("Primary", "https://example.test/source")],
        extra_sources: Vec::new(),
        capabilities: Vec::new(),
        capability_gaps: Vec::new(),
        attempts: Vec::new(),
        diagnostic: None,
    }
}

fn journal(status: &'static str, reference: Option<&str>, warning: Option<&str>) -> JournalOutcome {
    JournalOutcome {
        status,
        reference: reference.map(Into::into),
        warning: warning.map(Into::into),
    }
}

fn search(result: Result<SearchOutcome, Box<SearchFailure>>, journal: &JournalOutcome) -> Rendered {
    render(CommandOutput::Search {
        result,
        journal: journal.clone(),
        presentation: presentation(false),
    })
}

#[test]
fn a_search_keeps_its_journal_reference_and_names_the_journal_status_only_when_it_failed() {
    let written = search(
        Ok(answered()),
        &journal("written", Some("/journal/1.json"), None),
    );
    let failed = search(
        Ok(answered()),
        &journal("failed", None, Some("File exists (os error 17)")),
    );

    assert_eq!(
        (written.json().clone(), failed.json().clone()),
        (
            json!({
                "ok": true,
                "answer": "answer",
                "sources": [{"title": "Primary", "url": "https://example.test/source"}],
                "journal_ref": "/journal/1.json",
            }),
            json!({
                "ok": true,
                "answer": "answer",
                "sources": [{"title": "Primary", "url": "https://example.test/source"}],
                "journal_status": "failed",
                "warnings": ["Search Result Journal warning: File exists (os error 17)"],
            }),
        )
    );
}

fn candidate(title: &str, url: &str, summary: Option<&str>) -> SearchCandidate {
    SearchCandidate::from_source(
        Source {
            text: summary.map(Into::into),
            ..Source::new(title, url)
        },
        "tavily",
        Capability::WebSearch,
    )
    .expect("an HTTP candidate")
}

fn failed_search(extra_sources: Vec<SearchCandidate>) -> SearchFailure {
    SearchFailure {
        error: ProviderError {
            kind: AttemptErrorKind::Auth,
            message: "bad key".into(),
            attempts: vec![attempt("xai", AttemptErrorKind::Auth)],
            diagnostic: None,
        },
        extra_sources,
        capability_gaps: vec![CapabilityGap {
            capability: Capability::DocsSearch,
            reason: "no_configured_provider",
            providers_skipped: vec!["exa".into()],
        }],
    }
}

#[test]
fn a_failed_search_keeps_its_gaps_candidates_and_journal_reference_beside_the_error() {
    let rendered = search(
        Err(Box::new(failed_search(vec![candidate(
            "Candidate",
            "https://example.test/candidate",
            Some("Candidate summary"),
        )]))),
        &journal("written", Some("/journal/1.json"), None),
    );

    assert_eq!(
        (
            rendered.exit_code,
            &rendered.json()["error"]["code"],
            &rendered.json()["error"]["hint"],
            &rendered.json()["capability_gaps"][0]["capability"],
            &rendered.json()["extra_sources"][0]["url"],
            rendered.json()["extra_sources"][0].get("summary"),
            &rendered.json()["extra_sources_truncated"],
            &rendered.json()["journal_ref"],
        ),
        (
            4,
            &json!("auth"),
            &json!("run `forager doctor --provider xai` to check its keys"),
            &json!("docs_search"),
            &json!("https://example.test/candidate"),
            None,
            &json!(false),
            &json!("/journal/1.json"),
        )
    );
}

#[test]
fn a_failed_search_cuts_its_candidates_to_the_payload_target() {
    let candidates = (0..20)
        .map(|index| {
            candidate(
                &format!("{index} {}", "long title ".repeat(30)),
                &format!("https://example.test/candidate/{index}"),
                None,
            )
        })
        .collect();

    let rendered = search(
        Err(Box::new(failed_search(candidates))),
        &journal("written", Some("/journal/1.json"), None),
    );
    let kept = rendered.json()["extra_sources"]
        .as_array()
        .map_or(0, Vec::len);

    assert_eq!(
        (
            &rendered.json()["extra_sources_truncated"],
            rendered.json().to_string().len() <= FAILURE_PAYLOAD_TARGET_BYTES,
            (1..20).contains(&kept),
        ),
        (&json!(true), true, true),
        "kept {kept}"
    );
}

#[test]
fn failure_candidates_stop_before_the_payload_target_is_exceeded() {
    let candidate = json!("abcd");
    let candidate_len = candidate.to_string().len();
    let base_len = FAILURE_PAYLOAD_TARGET_BYTES - 2 * candidate_len - 1;

    let (kept, truncated) = fit_failure_candidates(
        base_len,
        vec![candidate.clone(), candidate.clone(), candidate],
    );

    assert_eq!((kept.len(), truncated), (2, true));
}

#[test]
fn a_default_failure_stays_within_the_payload_target_with_every_provider_failing_at_length() {
    let attempts = (0..12)
        .map(|index| ProviderAttempt {
            provider: [
                "p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9", "pa", "pb",
            ][index],
            message: "界".repeat(400),
            ..attempt("p", AttemptErrorKind::RateLimited)
        })
        .collect();

    let rendered = fetch(
        Err(ProviderError {
            kind: AttemptErrorKind::RateLimited,
            message: "界".repeat(600),
            attempts,
            diagnostic: None,
        }),
        false,
    );

    assert!(
        rendered.json().to_string().len() <= FAILURE_PAYLOAD_TARGET_BYTES,
        "{}",
        rendered.json().to_string().len()
    );
}
