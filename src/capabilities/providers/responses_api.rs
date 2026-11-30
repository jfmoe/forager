//! The Responses API transport that every provider speaking the protocol shares: the request
//! body, the SSE stream, terminal failure events, and the text and citations of a completed
//! response, whole or as its final reply. Each caller builds its own request and decodes the
//! completed response itself; failure messages name the caller's service.

use std::collections::HashMap;

use eventsource_stream::Event;
use futures_util::{Stream, StreamExt};
use reqwest::{Client, StatusCode};
use serde::Serialize;
use serde_json::Value;

use crate::credentials::CredentialPool;
use crate::net::{
    AttemptFailure, RetryPolicy, error_kind_for_status, read_capped_sse, send_provider_request,
};
use crate::providers::execution::ExecutionSettings;
use crate::providers::shared::redacted_urls_message;
use crate::redact::{Secret, redact_url};
use crate::types::{AttemptErrorKind, AttemptTarget, Deadline, Source};

/// One streamed Responses API request.
#[derive(Serialize)]
pub(super) struct ResponsesRequest<'a> {
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
    input: [InputMessage<'a>; 1],
    stream: bool,
    tools: Vec<Value>,
    /// The structured output format, for a caller that decodes JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'static str>,
}

#[derive(Serialize)]
struct InputMessage<'a> {
    role: &'static str,
    content: &'a str,
}

impl<'a> ResponsesRequest<'a> {
    /// Returns a request that sends `input` as the user's message.
    pub(super) fn new(
        model: &'a str,
        instructions: Option<&'a str>,
        input: &'a str,
        tools: Vec<Value>,
    ) -> Self {
        Self {
            model,
            instructions,
            input: [InputMessage {
                role: "user",
                content: input,
            }],
            stream: true,
            tools,
            text: None,
            tool_choice: None,
        }
    }

    /// Requires the model to call a tool before it answers.
    pub(super) fn requiring_tool(mut self) -> Self {
        self.tool_choice = Some("required");
        self
    }

    /// Asks for output in the `format` of the Responses API `text.format` field.
    pub(super) fn with_format(mut self, format: Value) -> Self {
        self.text = Some(Value::Object(serde_json::Map::from_iter([(
            "format".to_owned(),
            format,
        )])));
        self
    }
}

/// The Responses endpoint of one provider.
pub(super) struct ResponsesEndpoint<'a> {
    /// The provider its attempts record.
    pub(super) provider: &'static str,
    /// The service failure messages name, such as `xAI Responses`.
    pub(super) service: &'static str,
    pub(super) timeout_message: &'static str,
    /// The API base URL; requests go to its `/responses` path.
    pub(super) url: &'a str,
    pub(super) client: &'a Client,
    pub(super) credentials: &'a CredentialPool,
}

impl ResponsesEndpoint<'_> {
    /// Returns the settings of one request: streamed, bounded only by the command deadline.
    pub(super) fn settings(
        &self,
        target: AttemptTarget,
        model: String,
        retry_policy: RetryPolicy,
        deadline: Deadline,
    ) -> ExecutionSettings {
        ExecutionSettings {
            provider: self.provider,
            target,
            retry_policy,
            deadline,
            attempt_timeout: deadline.remaining().unwrap_or_default(),
            timeout_message: self.timeout_message,
            model: Some(model),
            transport: Some("sse"),
            endpoint_host: reqwest::Url::parse(self.url)
                .ok()
                .and_then(|url| url.host_str().map(ToOwned::to_owned)),
        }
    }

    /// Sends one request and returns the HTTP status and the completed response.
    pub(super) async fn complete(
        &self,
        body: &ResponsesRequest<'_>,
        credential: &Secret,
    ) -> Result<(u16, Completed), AttemptFailure> {
        let endpoint = format!("{}/responses", self.url.trim_end_matches('/'));
        let request = self
            .client
            .post(endpoint)
            .bearer_auth(credential.expose())
            .header("accept", "text/event-stream")
            .json(body);
        let response = send_provider_request(request, self.credentials).await?;
        let service = self.service;
        let (status, events) = read_capped_sse(
            response,
            self.credentials,
            |body, _| request_failure_message(service, body),
            format!("{service} returned invalid SSE"),
        )
        .await?;
        let completed = completed_from_events(service, events, self.credentials).await?;
        Ok((status, completed))
    }
}

/// A completed response, with the text its stream had sent before the final reply.
pub(super) struct Completed {
    pub(super) response: Value,
    /// The text each output part had streamed when the response's last non-message item, such
    /// as a tool call, opened, keyed by the part's output and content index.
    earlier_turns: HashMap<(u64, u64), String>,
}

impl Completed {
    /// A completed response whose stream showed nothing before it.
    #[cfg(test)]
    pub(super) fn whole(response: Value) -> Self {
        Self {
            response,
            earlier_turns: HashMap::new(),
        }
    }
}

/// Reads the stream to its `response.completed` payload; a failed or incomplete response fails
/// the attempt.
async fn completed_from_events<S>(
    service: &str,
    mut events: S,
    credentials: &CredentialPool,
) -> Result<Completed, AttemptFailure>
where
    S: Stream<Item = Result<Event, AttemptFailure>> + Unpin,
{
    let mut completed = None;
    let mut streamed = HashMap::<(u64, u64), String>::new();
    let mut earlier_turns = HashMap::new();
    while let Some(event) = events.next().await {
        let event = event?;
        let Some(mut payload) = parse_event_data(&event.data).map_err(|error| AttemptFailure {
            kind: AttemptErrorKind::Runtime,
            status: Some(200),
            message: redacted_urls_message(
                &format!("{service} returned invalid event JSON: {error}"),
                credentials,
            ),
        })?
        else {
            continue;
        };
        match payload.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta") => {
                if let (Some(part), Some(delta)) = (
                    part_index(&payload),
                    payload.get("delta").and_then(Value::as_str),
                ) {
                    streamed.entry(part).or_default().push_str(delta);
                }
            }
            Some("response.output_item.added")
                if payload.pointer("/item/type").and_then(Value::as_str) != Some("message") =>
            {
                earlier_turns.clone_from(&streamed);
            }
            Some("response.completed") => {
                let response = payload
                    .get_mut("response")
                    .map(Value::take)
                    .ok_or_else(|| AttemptFailure {
                        kind: AttemptErrorKind::Runtime,
                        status: Some(200),
                        message: format!("{service} response.completed omitted response data"),
                    })?;
                completed = Some(response);
            }
            Some("response.failed" | "response.incomplete") => {
                return Err(AttemptFailure {
                    kind: terminal_error_kind(&payload),
                    status: Some(200),
                    message: redacted_urls_message(
                        &terminal_message(service, &payload),
                        credentials,
                    ),
                });
            }
            _ => {}
        }
    }
    completed
        .map(|response| Completed {
            response,
            earlier_turns,
        })
        .ok_or_else(|| AttemptFailure {
            kind: AttemptErrorKind::Runtime,
            status: Some(200),
            message: format!("{service} stream ended before response.completed"),
        })
}

/// The output and content index of the part a streamed event belongs to.
fn part_index(event: &Value) -> Option<(u64, u64)> {
    Some((
        event.get("output_index")?.as_u64()?,
        event.get("content_index")?.as_u64()?,
    ))
}

/// Returns the final reply of a completed response, the output text streamed after its last
/// non-message item opened, and the sources it cites. The earlier turns' text is the model
/// narrating its searches, which no caller should relay, so a part left with no reply text
/// cites nothing.
///
/// xAI streams every turn into one part and indexes its citations against the last turn alone,
/// so of a part that held earlier turns, only a citation whose URL the reply names belongs to
/// the reply. A reply that keeps no such citation cites those that span no text: xAI attaches
/// one for each page its searches returned when the reply cites none inline. Of those, only the
/// pages the response opened are its sources, in the order it opened them; when it opened none
/// of them, every one is.
pub(super) fn final_reply(
    service: &str,
    completed: &Completed,
) -> Result<(String, Vec<Source>), AttemptFailure> {
    let opened = opened_pages(&completed.response);
    let mut replies = Vec::new();
    let mut sources = Vec::new();
    for part in text_parts(&completed.response) {
        let after_earlier_turns = completed
            .earlier_turns
            .get(&part.index)
            .and_then(|earlier| part.text.strip_prefix(earlier.as_str()))
            .filter(|rest| rest.len() < part.text.len());
        let reply = after_earlier_turns.unwrap_or(part.text).trim();
        if reply.is_empty() {
            continue;
        }
        replies.push(reply);
        let (spanning_no_text, spanning_text): (Vec<_>, Vec<_>) = part
            .citations
            .into_iter()
            .partition(|citation| citation.spans_no_text);
        let cited: Vec<_> = spanning_text
            .into_iter()
            .filter(|citation| after_earlier_turns.is_none() || reply.contains(citation.url))
            .collect();
        let cited = if cited.is_empty() {
            opened_or_all(spanning_no_text, &opened)
        } else {
            cited
        };
        sources.extend(cited.iter().map(Citation::source));
    }
    Ok((answer(service, &replies)?, sources))
}

/// Returns the output text of a completed response and the sources its `url_citation`
/// annotations name.
pub(super) fn output_text(
    service: &str,
    response: &Value,
) -> Result<(String, Vec<Source>), AttemptFailure> {
    let mut texts = Vec::new();
    let mut sources = Vec::new();
    for part in text_parts(response) {
        texts.push(part.text.trim());
        sources.extend(part.citations.iter().map(Citation::source));
    }
    Ok((answer(service, &texts)?, sources))
}

/// One `output_text` part of a completed response.
struct TextPart<'a> {
    /// The part's output and content index.
    index: (u64, u64),
    text: &'a str,
    citations: Vec<Citation<'a>>,
}

/// A `url_citation` annotation with a web URL.
#[derive(Clone, Copy)]
struct Citation<'a> {
    url: &'a str,
    /// Empty when the annotation has none or repeats the URL.
    title: &'a str,
    /// Whether both indices are present and equal, so the citation marks no text.
    spans_no_text: bool,
}

impl Citation<'_> {
    fn source(&self) -> Source {
        Source::new(self.title, self.url)
    }
}

fn output_items(response: &Value) -> impl Iterator<Item = &Value> {
    response
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn text_parts(response: &Value) -> Vec<TextPart<'_>> {
    let mut parts = Vec::new();
    for (output_index, item) in (0_u64..).zip(output_items(response)) {
        let contents = item
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for (content_index, content) in (0_u64..).zip(contents) {
            if content.get("type").and_then(Value::as_str) != Some("output_text") {
                continue;
            }
            parts.push(TextPart {
                index: (output_index, content_index),
                text: content
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                citations: content
                    .get("annotations")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(citation)
                    .collect(),
            });
        }
    }
    parts
}

fn citation(annotation: &Value) -> Option<Citation<'_>> {
    if annotation.get("type").and_then(Value::as_str) != Some("url_citation") {
        return None;
    }
    let url = annotation
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))?;
    let index = |field| annotation.get(field).and_then(Value::as_u64);
    Some(Citation {
        url,
        title: annotation
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|title| *title != url)
            .unwrap_or_default(),
        spans_no_text: index("start_index").is_some_and(|start| index("end_index") == Some(start)),
    })
}

/// The URLs of the pages a response's web searches opened, in the order of their items in the
/// completed output, which is the order the model opened them in.
fn opened_pages(response: &Value) -> Vec<&str> {
    output_items(response)
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("web_search_call"))
        .filter_map(|item| item.get("action"))
        .filter(|action| action.get("type").and_then(Value::as_str) == Some("open_page"))
        .filter_map(|action| action.get("url").and_then(Value::as_str))
        .collect()
}

/// The `citations` of the pages in `opened`, in its order; all of them when it holds none. A
/// citation and an opened page are one page when their URLs match as source deduplication
/// compares them.
fn opened_or_all<'a>(citations: Vec<Citation<'a>>, opened: &[&str]) -> Vec<Citation<'a>> {
    let of_opened: Vec<_> = opened
        .iter()
        .map(|url| redact_url(url))
        .filter_map(|url| {
            citations
                .iter()
                .find(|citation| redact_url(citation.url) == url)
        })
        .copied()
        .collect();
    if of_opened.is_empty() {
        citations
    } else {
        of_opened
    }
}

/// Joins the non-empty `texts` into an answer; none at all fails the attempt.
fn answer(service: &str, texts: &[&str]) -> Result<String, AttemptFailure> {
    let answer = texts
        .iter()
        .filter(|text| !text.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n\n");
    if answer.is_empty() {
        return Err(AttemptFailure {
            kind: AttemptErrorKind::Runtime,
            status: Some(200),
            message: format!("{service} response.completed contained no output_text"),
        });
    }
    Ok(answer)
}

fn terminal_message(service: &str, event: &Value) -> String {
    let event_type = event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("a terminal failure");
    event
        .get("error")
        .or_else(|| {
            event
                .get("response")
                .and_then(|response| response.get("error"))
        })
        .and_then(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| error.as_str())
        })
        .map_or_else(
            || format!("{service} ended with {event_type}"),
            |message| format!("{service} ended with {event_type}: {message}"),
        )
}

fn request_failure_message(service: &str, body: &str) -> String {
    if body.trim().is_empty() {
        format!("{service} request failed")
    } else {
        body.to_owned()
    }
}

fn parse_event_data(data: &str) -> Result<Option<Value>, serde_json::Error> {
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return Ok(None);
    }
    serde_json::from_str(data).map(Some)
}

fn terminal_error_kind(event: &Value) -> AttemptErrorKind {
    let response = event.get("response");
    let error = event.get("error");
    let response_error = response.and_then(|response| response.get("error"));
    let incomplete_reason = event
        .get("incomplete_details")
        .or_else(|| response.and_then(|response| response.get("incomplete_details")))
        .and_then(|details| details.get("reason"));

    [
        event.get("code"),
        error.and_then(|error| error.get("code")),
        error.and_then(|error| error.get("type")),
        error.filter(|error| error.is_string() || error.is_number()),
        response.and_then(|response| response.get("code")),
        response_error.and_then(|error| error.get("code")),
        response_error.and_then(|error| error.get("type")),
        response_error.filter(|error| error.is_string() || error.is_number()),
        incomplete_reason,
        error.and_then(|error| error.get("status")),
        response_error.and_then(|error| error.get("status")),
        event.get("status"),
        response.and_then(|response| response.get("status")),
    ]
    .into_iter()
    .flatten()
    .find_map(classify_terminal_signal)
    .unwrap_or(AttemptErrorKind::Runtime)
}

fn classify_terminal_signal(signal: &Value) -> Option<AttemptErrorKind> {
    if let Some(status) = signal
        .as_u64()
        .and_then(|status| u16::try_from(status).ok())
        .or_else(|| signal.as_str().and_then(|status| status.parse().ok()))
        .and_then(|status| StatusCode::from_u16(status).ok())
    {
        let kind = error_kind_for_status(status, "");
        return (kind != AttemptErrorKind::Runtime).then_some(kind);
    }
    match signal.as_str()? {
        "server_error" | "network_error" | "connection_error" | "overloaded" => {
            Some(AttemptErrorKind::Network)
        }
        "timeout" | "request_timeout" => Some(AttemptErrorKind::Timeout),
        "rate_limited" | "rate_limit_exceeded" => Some(AttemptErrorKind::RateLimited),
        "insufficient_quota" | "quota_exceeded" => Some(AttemptErrorKind::QuotaExhausted),
        "authentication_error" | "invalid_api_key" | "unauthorized" | "permission_denied" => {
            Some(AttemptErrorKind::Auth)
        }
        "invalid_request" | "invalid_request_error" | "invalid_parameter" => {
            Some(AttemptErrorKind::UpstreamRejected)
        }
        "content_filter" | "max_output_tokens" | "max_tokens" => {
            Some(AttemptErrorKind::FilteredOrTruncated)
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "responses_api_tests.rs"]
mod tests;
