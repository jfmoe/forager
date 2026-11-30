//! The Responses stream rules every provider speaking the protocol shares: the events of a
//! stream, its terminal failures, the size cap and the text and citations of a completed
//! response.

use std::fmt::Write as _;

use eventsource_stream::{Event, Eventsource};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};

use super::{
    Completed, ResponsesEndpoint, ResponsesRequest, completed_from_events, final_reply,
    output_text, parse_event_data, terminal_error_kind,
};
use crate::credentials::CredentialPool;
use crate::fixture_server::{Fixture, block_on};
use crate::main_search_samples::{answer_with, completed_events, failed_event, stored_answer};
use crate::net::{AttemptFailure, MAX_RESPONSE_BYTES, build_client};
use crate::samples::{sample, sample_json};
use crate::types::AttemptErrorKind;

const SERVICE: &str = "Test Responses";
const KEY: &str = "responses-key";

fn credentials() -> CredentialPool {
    CredentialPool::new("xai", vec![KEY.into()])
}

/// Reads the SSE `body` to its completed response, as a stream that arrives whole.
fn completed(body: &str) -> Result<Value, AttemptFailure> {
    streamed(body).map(|completed| completed.response)
}

/// Reads the SSE `body`, as a stream that arrives whole, to its completed response and what the
/// stream showed before it.
fn streamed(body: &str) -> Result<Completed, AttemptFailure> {
    let events = Box::pin(
        stream::iter([Ok::<_, std::io::Error>(body.as_bytes().to_vec())])
            .eventsource()
            .map(|event| {
                event.map_err(|error| AttemptFailure {
                    kind: AttemptErrorKind::Network,
                    status: Some(200),
                    message: error.to_string(),
                })
            }),
    );
    block_on(completed_from_events(SERVICE, events, &credentials()))
}

/// Sends one request to a Responses endpoint at a fixture that streams `body`, and returns the
/// completed response.
fn complete_from(body: &str) -> Result<Value, AttemptFailure> {
    let fixture = Fixture::start(200, "text/event-stream", body);
    let client = build_client(true).expect("build client");
    let credentials = credentials();
    let url = format!("{}/v1", fixture.url);
    let endpoint = ResponsesEndpoint {
        provider: "xai",
        service: SERVICE,
        timeout_message: "Test Responses request timed out",
        url: &url,
        client: &client,
        credentials: &credentials,
    };
    let outcome = block_on(endpoint.complete(
        &ResponsesRequest::new("test-model", None, "query", Vec::new()),
        &KEY.into(),
    ));
    fixture.finish();
    outcome.map(|(_, completed)| completed.response)
}

/// `event` with each field at a path of object keys set to its value.
fn with(mut event: Value, fields: &[(&[&str], Value)]) -> Value {
    for (path, value) in fields {
        let (last, parents) = path.split_last().expect("a field path");
        let target = parents
            .iter()
            .fold(&mut event, |object, key| &mut object[*key]);
        target[*last] = value.clone();
    }
    event
}

/// The stored `response.failed` event with `fields` set.
fn failed(fields: &[(&[&str], Value)]) -> Value {
    with(failed_event("xai"), fields)
}

/// The stored `response.incomplete` event with `reason` as its incomplete reason.
fn incomplete(reason: &str) -> Value {
    with(
        sample_json("xai/response-incomplete.json"),
        &[(&["response", "incomplete_details", "reason"], json!(reason))],
    )
}

/// The stored `response.output_text.delta` event carrying `text`.
fn delta(text: &str) -> Value {
    with(
        sample_json("xai/output-text-delta.json"),
        &[(&["delta"], json!(text))],
    )
}

fn failure<T>(result: Result<T, AttemptFailure>) -> (AttemptErrorKind, String) {
    let error = result.err().expect("the stream fails");
    (error.kind, error.message)
}

#[test]
fn terminal_classification_uses_only_structured_signals() {
    let cases = [
        (
            failed(&[(&["error", "code"], json!("server_error"))]),
            AttemptErrorKind::Network,
        ),
        (
            failed(&[(&["response", "error", "code"], json!("request_timeout"))]),
            AttemptErrorKind::Timeout,
        ),
        (
            failed(&[(&["error", "code"], json!("rate_limit_exceeded"))]),
            AttemptErrorKind::RateLimited,
        ),
        (
            failed(&[(&["response", "error", "code"], json!("insufficient_quota"))]),
            AttemptErrorKind::QuotaExhausted,
        ),
        (
            failed(&[
                (&["status"], json!(429)),
                (&["error", "code"], json!("insufficient_quota")),
            ]),
            AttemptErrorKind::QuotaExhausted,
        ),
        (
            failed(&[(&["error", "code"], json!("invalid_api_key"))]),
            AttemptErrorKind::Auth,
        ),
        (
            failed(&[(&["error", "code"], json!("invalid_request_error"))]),
            AttemptErrorKind::UpstreamRejected,
        ),
        (
            incomplete("content_filter"),
            AttemptErrorKind::FilteredOrTruncated,
        ),
        (
            incomplete("max_output_tokens"),
            AttemptErrorKind::FilteredOrTruncated,
        ),
        (
            failed(&[(&["status"], json!(503))]),
            AttemptErrorKind::Network,
        ),
        (
            failed(&[(&["error", "message"], json!("rate limit exceeded"))]),
            AttemptErrorKind::Runtime,
        ),
        (
            failed(&[(&["response", "status"], json!("failed"))]),
            AttemptErrorKind::Runtime,
        ),
    ];

    for (payload, expected) in cases {
        assert_eq!(terminal_error_kind(&payload), expected, "{payload}");
    }
}

#[test]
fn completed_response_requires_nonempty_output_text() {
    let answers = ["xai", "openai"].map(|provider| {
        output_text(SERVICE, &stored_answer(provider)).is_ok_and(|(answer, _)| !answer.is_empty())
    });
    let mut reasoning_only = stored_answer("xai");
    reasoning_only["output"][0]["content"] = json!([{"type": "reasoning", "text": "hidden"}]);

    assert_eq!(
        (answers, failure(output_text(SERVICE, &reasoning_only))),
        (
            [true, true],
            (
                AttemptErrorKind::Runtime,
                "Test Responses response.completed contained no output_text".to_owned()
            )
        )
    );
}

#[test]
fn an_untitled_citation_becomes_a_source_that_serializes_without_a_title() {
    let mut response = answer_with("xai", "answer", &[("https://example.test/untitled", "")]);
    response["output"][0]["content"][0]["annotations"][0]
        .as_object_mut()
        .expect("annotation")
        .remove("title");

    let (_, sources) = output_text(SERVICE, &response).expect("the answer decodes");

    assert_eq!(
        serde_json::to_value(&sources).expect("encode sources"),
        json!([{"url": "https://example.test/untitled"}])
    );
}

#[test]
fn event_data_ignores_controls_and_rejects_malformed_payloads() {
    assert_eq!(parse_event_data("").ok(), Some(None));
    assert_eq!(parse_event_data(" [DONE] ").ok(), Some(None));
    assert_eq!(
        parse_event_data(&sample("xai/output-text-delta.json"))
            .ok()
            .flatten()
            .and_then(|payload| payload["type"].as_str().map(str::to_owned)),
        Some("response.output_text.delta".into())
    );
    assert!(parse_event_data("{not-json}").is_err());
}

#[test]
fn a_stream_yields_its_completed_response_past_comments_controls_and_deltas() {
    let response = stored_answer("xai");
    let delta = delta("Final");
    let body = format!(
        ": keepalive\n\ndata:\n\ndata: [DONE]\n\nevent: response.output_text.delta\ndata: {delta}\n\n{}",
        completed_events(&response)
    );

    assert_eq!(completed(&body).ok(), Some(response));
}

#[test]
fn unknown_terminals_missing_completion_and_malformed_frames_are_runtime_failures() {
    let mut unknown_incomplete = sample_json("xai/response-incomplete.json");
    unknown_incomplete["response"]
        .as_object_mut()
        .expect("stored response")
        .remove("incomplete_details");
    let cases = [
        (
            failed(&[(&["error", "message"], json!("upstream failed"))]).to_string(),
            "Test Responses ended with response.failed: upstream failed",
        ),
        (
            unknown_incomplete.to_string(),
            "Test Responses ended with response.incomplete",
        ),
        (
            delta("partial").to_string(),
            "Test Responses stream ended before response.completed",
        ),
        (
            "{not-json}".to_owned(),
            "Test Responses returned invalid event JSON: ",
        ),
    ];

    for (event, message) in cases {
        let body = format!("data: {event}\n\n");
        let (kind, actual) = failure(completed(&body));

        assert_eq!(
            (kind, actual.starts_with(message)),
            (AttemptErrorKind::Runtime, true),
            "{body}: {actual}"
        );
    }
}

#[test]
fn event_stream_rejects_transport_errors_and_missing_completion() {
    let credentials = credentials();

    block_on(async {
        let transport = stream::iter([Err(AttemptFailure {
            kind: AttemptErrorKind::Network,
            status: Some(200),
            message: "connection reset".into(),
        })]);
        assert_eq!(
            completed_from_events(SERVICE, transport, &credentials)
                .await
                .err()
                .map(|error| error.kind),
            Some(AttemptErrorKind::Network)
        );

        let missing_completion = stream::iter([Ok::<_, AttemptFailure>(Event {
            data: delta("partial").to_string(),
            ..Event::default()
        })]);
        assert_eq!(
            completed_from_events(SERVICE, missing_completion, &credentials)
                .await
                .err()
                .map(|error| error.kind),
            Some(AttemptErrorKind::Runtime)
        );
    });
}

#[test]
fn a_stream_larger_than_four_mibibytes_is_a_runtime_failure() {
    let body = format!("data: {}\n\n", "x".repeat(MAX_RESPONSE_BYTES));

    assert_eq!(
        failure(complete_from(&body)),
        (
            AttemptErrorKind::Runtime,
            "response exceeded 4 MiB".to_owned()
        )
    );
}

#[test]
fn bytes_after_the_completed_event_count_toward_the_four_mibibyte_cap() {
    let body = format!(
        "{}data: {}\n\n",
        completed_events(&stored_answer("xai")),
        "x".repeat(MAX_RESPONSE_BYTES)
    );

    assert_eq!(
        failure(complete_from(&body)),
        (
            AttemptErrorKind::Runtime,
            "response exceeded 4 MiB".to_owned()
        )
    );
}

#[test]
fn a_complete_stream_of_exactly_four_mibibytes_is_accepted() {
    let response = stored_answer("xai");
    let completed = completed_events(&response);
    let padding = "x".repeat(MAX_RESPONSE_BYTES - completed.len() - 3);
    let body = format!(":{padding}\n\n{completed}");

    assert_eq!(
        (body.len(), complete_from(&body).ok()),
        (MAX_RESPONSE_BYTES, Some(response))
    );
}

/// The stored stream at `path` with `edit` applied to its completed response.
fn with_completed(path: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut edit = Some(edit);
    let mut stream = String::new();
    for block in sample(path)
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
    {
        let (event, data) = block.split_once("\ndata: ").expect("an SSE event");
        let mut data: Value = serde_json::from_str(data).expect("event JSON");
        if data["type"] == "response.completed"
            && let Some(edit) = edit.take()
        {
            edit(&mut data["response"]);
        }
        let _ = write!(stream, "{event}\ndata: {data}\n\n");
    }
    stream
}

/// The stored narrated xAI stream with one more citation on its message: a copy of its first
/// citation with `edit` applied.
fn narrated_with_citation(edit: impl FnOnce(&mut Value)) -> String {
    with_completed("xai/search-narrated.sse", |response| {
        let annotations = response["output"][0]["content"][0]["annotations"]
            .as_array_mut()
            .expect("stored annotations");
        let mut citation = annotations[0].clone();
        edit(&mut citation);
        annotations.push(citation);
    })
}

/// The final reply's source URLs of the SSE `body`.
fn reply_urls(body: &str) -> Vec<String> {
    let completed = streamed(body).expect("the stream completes");
    let (_, sources) = final_reply(SERVICE, &completed).expect("the reply decodes");
    sources.into_iter().map(|source| source.url).collect()
}

#[test]
fn a_final_reply_cites_only_the_pages_its_own_text_names() {
    let narrated_only = "https://example.test/read-while-narrating";
    let completed = streamed(&narrated_with_citation(|citation| {
        citation["url"] = json!(narrated_only);
    }))
    .expect("the stream completes");
    let cites =
        |sources: &[crate::types::Source]| sources.iter().any(|source| source.url == narrated_only);

    let (answer, sources) = final_reply(SERVICE, &completed).expect("the reply decodes");
    let (whole, whole_sources) =
        output_text(SERVICE, &completed.response).expect("the whole text decodes");

    assert_eq!(
        (
            answer.split("**").nth(1),
            whole.split('.').next(),
            cites(&sources),
            cites(&whole_sources),
        ),
        (
            Some("Latest stable Rust release: 1.100.1"),
            Some(
                "I'll look up the current latest stable Rust release and its main changes from official sources"
            ),
            false,
            true,
        )
    );
}

#[test]
fn a_citation_spanning_no_text_of_a_narration_turn_stays_out_of_the_reply() {
    let narrated = with_completed("openai/search-narrated.sse", |response| {
        let citation = &mut response["output"][0]["content"][0]["annotations"][0];
        citation["start_index"] = json!(0);
        citation["end_index"] = json!(0);
    });

    assert_eq!(
        reply_urls(&narrated),
        reply_urls(&sample("openai/search-narrated.sse"))
    );
}

/// The stored uncited xAI stream with every page it opened replaced by one its searches did not
/// return, and `edit` applied to its completed response.
fn uncited_opening_none_of_its_pool(edit: impl FnOnce(&mut Value)) -> String {
    with_completed("xai/search-uncited.sse", |response| {
        for item in response["output"].as_array_mut().expect("stored output") {
            if item["action"]["type"] == "open_page" {
                item["action"]["url"] = json!("https://example.test/opened-elsewhere");
            }
        }
        edit(response);
    })
}

const UNCITED_POOL: [&str; 7] = [
    "https://wisevoter.com/world/2026/11/25/rust-1-100-0-stabilizes-never-type",
    "https://rust-game.info/news/",
    "https://blog.rust-lang.org/2026/11/12/Rust-1.100.0/",
    "https://www.rust-lang.org/",
    "https://www.rust-lang.org/learn",
    "https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/",
    "https://doc.rust-lang.org/releases.html",
];

#[test]
fn a_reply_without_citations_cites_every_page_its_searches_returned_when_it_opened_none_of_them() {
    assert_eq!(
        reply_urls(&uncited_opening_none_of_its_pool(|_| {})),
        UNCITED_POOL
    );
}

#[test]
fn a_citation_without_indices_belongs_to_the_reply_only_when_the_reply_names_it() {
    let with_unindexed = uncited_opening_none_of_its_pool(|response| {
        let annotations = response["output"][0]["content"][0]["annotations"]
            .as_array_mut()
            .expect("stored annotations");
        let mut citation = annotations[0].clone();
        citation["url"] = json!("https://example.test/cited-without-indices");
        let fields = citation.as_object_mut().expect("a citation object");
        fields.remove("start_index");
        fields.remove("end_index");
        annotations.push(citation);
    });

    assert_eq!(reply_urls(&with_unindexed), UNCITED_POOL);
}

#[test]
fn an_opened_page_matches_its_citation_as_source_deduplication_compares_urls() {
    let opened_at_a_fragment = with_completed("xai/search-uncited.sse", |response| {
        for item in response["output"].as_array_mut().expect("stored output") {
            if item["action"]["type"] == "open_page" {
                let url = item["action"]["url"].as_str().expect("an opened URL");
                item["action"]["url"] = json!(format!("{url}#section"));
            }
        }
    });

    assert_eq!(
        reply_urls(&opened_at_a_fragment),
        reply_urls(&sample("xai/search-uncited.sse"))
    );
}
