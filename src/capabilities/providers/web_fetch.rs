//! The HTTP Web Fetch providers behind one adapter: Jina, Tavily and Firecrawl.
//!
//! The no-wildcard rule covers every match in this module, so a new Web Fetch provider is a
//! compile error at each request, decoding and message site that must handle it.
#![deny(clippy::wildcard_enum_match_arm)]

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::json;

use crate::catalog::{self, Credentials};
use crate::config::WebFetchProviderConfig;
use crate::credentials::CredentialPool;
use crate::net::{
    AttemptFailure, CONTENT_TRUNCATED_DIAGNOSTIC, RetryPolicy, combine_diagnostics,
    json_string_prefix, read_truncatable_content, send_provider_request, truncate_message,
};
use crate::providers::ProviderId;
use crate::providers::execution::{ExecutionSettings, execute_optional, execute_v2};
use crate::providers::shared::redacted_urls_message;
use crate::redact::Secret;
use crate::types::ProviderError;
use crate::types::{AttemptErrorKind, AttemptTarget, Deadline, ProviderAttempt};

#[derive(Clone)]
pub(crate) struct FetchRequest {
    pub(crate) url: String,
}

/// Returns whether the URL names a PDF, for the thin-content gate.
pub(crate) fn is_pdf_url(url: &str) -> bool {
    url.split(['?', '#'])
        .next()
        .is_some_and(|path| path.to_ascii_lowercase().ends_with(".pdf"))
}

pub(crate) struct ProviderFetchOutcome {
    pub(crate) provider: &'static str,
    pub(crate) content: String,
    /// The page title, when the provider reports one.
    pub(crate) title: Option<String>,
    /// The page's URL after redirects, when the provider reports one.
    pub(crate) final_url: Option<String>,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

pub(crate) trait WebFetch: Send + Sync {
    fn fetch<'a>(
        &'a self,
        request: &'a FetchRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderFetchOutcome, ProviderError>> + Send + 'a>>;
}

pub(crate) fn new(
    id: ProviderId,
    config: WebFetchProviderConfig,
    client: Client,
    credentials: CredentialPool,
    retry_policy: RetryPolicy,
    deadline: Deadline,
) -> Box<dyn WebFetch> {
    Box::new(HttpFetchProvider {
        service: Service::of(id),
        config,
        client,
        credentials,
        retry_policy,
        deadline,
    })
}

impl WebFetch for HttpFetchProvider {
    fn fetch<'a>(
        &'a self,
        request: &'a FetchRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderFetchOutcome, ProviderError>> + Send + 'a>>
    {
        Box::pin(self.execute(request))
    }
}

struct HttpFetchProvider {
    service: Service,
    config: WebFetchProviderConfig,
    client: Client,
    credentials: CredentialPool,
    retry_policy: RetryPolicy,
    deadline: Deadline,
}

/// The Web Fetch provider an adapter sends to.
#[derive(Clone, Copy)]
enum Service {
    Jina,
    Tavily,
    Firecrawl,
}

impl Service {
    fn of(id: ProviderId) -> Self {
        match id {
            ProviderId::Jina => Self::Jina,
            ProviderId::Tavily => Self::Tavily,
            ProviderId::Firecrawl => Self::Firecrawl,
            ProviderId::Xai
            | ProviderId::Openai
            | ProviderId::Exa
            | ProviderId::ArxivApi
            | ProviderId::SsrnCrossref
            | ProviderId::Serpapi
            | ProviderId::XiaohongshuBrowser
            | ProviderId::HnApi
            | ProviderId::YoutubeApi
            | ProviderId::YoutubeWeb
            | ProviderId::GeminiApi
            | ProviderId::PolymarketApi
            | ProviderId::RedditBrowser => {
                unreachable!("only web fetch providers make fetch requests")
            }
        }
    }

    const fn id(self) -> ProviderId {
        match self {
            Self::Jina => ProviderId::Jina,
            Self::Tavily => ProviderId::Tavily,
            Self::Firecrawl => ProviderId::Firecrawl,
        }
    }

    /// Decodes the page of an answer `body`. When the response cap `truncated` the body, a body
    /// that no longer parses yields the content read before the cut, with nothing to judge.
    fn page(self, body: &str, truncated: bool) -> Result<FetchedPage, Rejection> {
        let decoded = match self {
            Self::Jina => serde_json::from_str::<JinaResponse>(body)
                .map_err(|error| format!("invalid Jina response: {error}"))
                .map(JinaResponse::page),
            Self::Tavily => serde_json::from_str::<TavilyResponse>(body)
                .map_err(|error| format!("invalid Tavily response: {error}"))
                .map(TavilyResponse::page),
            Self::Firecrawl => serde_json::from_str::<FirecrawlResponse>(body)
                .map_err(|error| format!("invalid Firecrawl response: {error}"))
                .map(FirecrawlResponse::page),
        };
        match decoded {
            Ok(page) => page,
            Err(_) if truncated => Ok(FetchedPage::content(self.truncated_content(body))),
            Err(message) => Err((AttemptErrorKind::Runtime, message)),
        }
    }

    fn truncated_content(self, body: &str) -> String {
        let key = match self {
            Self::Jina => "content",
            Self::Tavily => "raw_content",
            Self::Firecrawl => "markdown",
        };
        json_string_prefix(body, key).unwrap_or_else(|| body.to_owned())
    }
}

struct FetchBody {
    page: FetchedPage,
    truncated: bool,
}

/// What one provider read of the page.
struct FetchedPage {
    content: String,
    title: Option<String>,
    final_url: Option<String>,
}

impl FetchedPage {
    const fn content(content: String) -> Self {
        Self {
            content,
            title: None,
            final_url: None,
        }
    }
}

/// A page the provider answered for but did not deliver: the failure's kind and message.
type Rejection = (AttemptErrorKind, String);

/// Judges the HTTP status the target answered the provider with. Only a 2xx or a 304 is the
/// page; a 404 or a 410 says the page does not exist, and any other status, such as a block
/// page's 403 or a 5xx, is this provider's failure, because another provider may be answered
/// differently.
fn judge_target_status(status: Option<u16>) -> Result<(), Rejection> {
    match status {
        None | Some(200..=299 | 304) => Ok(()),
        Some(status @ (404 | 410)) => Err((
            AttemptErrorKind::NotFound,
            format!("the page answered HTTP {status}"),
        )),
        Some(status) => Err((
            AttemptErrorKind::UpstreamRejected,
            format!("the page answered HTTP {status}"),
        )),
    }
}

impl HttpFetchProvider {
    async fn execute(&self, request: &FetchRequest) -> Result<ProviderFetchOutcome, ProviderError> {
        let settings = ExecutionSettings {
            provider: self.service.id().name(),
            target: AttemptTarget::seam("web_fetch"),
            retry_policy: self.retry_policy,
            deadline: self.deadline,
            attempt_timeout: Duration::from_secs(self.config.timeout_seconds),
            timeout_message: match self.service {
                Service::Jina => "jina request timed out",
                Service::Tavily => "tavily request timed out",
                Service::Firecrawl => "firecrawl request timed out",
            },
            model: None,
            transport: Some("http"),
            endpoint_host: None,
        };
        let execution = match catalog::registration(self.service.id()).credentials {
            Credentials::Optional => {
                execute_optional(&self.credentials, settings, |credential, _| async move {
                    self.send_once(request, credential.as_ref()).await
                })
                .await
            }
            Credentials::Required => {
                execute_v2(&self.credentials, settings, |credential, _| async move {
                    self.send_once(request, Some(&credential)).await
                })
                .await
            }
            Credentials::Unused => unreachable!("every web fetch provider reads keys"),
        }?;
        let page = execution.value.page;
        Ok(ProviderFetchOutcome {
            provider: self.service.id().name(),
            content: page.content,
            title: page.title,
            final_url: page.final_url,
            attempts: execution.attempts,
            diagnostic: combine_diagnostics(
                [
                    execution.diagnostic,
                    execution
                        .value
                        .truncated
                        .then(|| CONTENT_TRUNCATED_DIAGNOSTIC.to_owned()),
                ]
                .into_iter()
                .flatten(),
            ),
        })
    }

    /// Sends one request; `credential` is `None` for an anonymous request.
    async fn send_once(
        &self,
        request: &FetchRequest,
        credential: Option<&Secret>,
    ) -> Result<(Option<u16>, FetchBody), AttemptFailure> {
        let request_builder = self.request(request, credential);
        let response = send_provider_request(request_builder, &self.credentials).await?;
        let body = read_truncatable_content(response, &self.credentials, failure_message).await?;
        let status = body.status;
        self.service
            .page(&body.text, body.truncated)
            .map(|page| {
                (
                    Some(status),
                    FetchBody {
                        page,
                        truncated: body.truncated,
                    },
                )
            })
            .map_err(|(kind, message)| AttemptFailure {
                kind,
                status: Some(status),
                message: self.redacted_error(&message),
            })
    }

    fn request(&self, request: &FetchRequest, credential: Option<&Secret>) -> RequestBuilder {
        let url = &request.url;
        match self.service {
            Service::Jina => {
                let endpoint = format!("{}/{}", self.config.url.trim_end_matches('/'), url);
                let mut request = authorized(self.client.get(endpoint), credential)
                    .header("x-return-format", "markdown")
                    .header("accept", "application/json");
                if !self.config.respond_with.is_empty() {
                    request = request.header("x-respond-with", &self.config.respond_with);
                }
                request
            }
            Service::Tavily => authorized(
                self.client
                    .post(format!("{}/extract", self.config.url.trim_end_matches('/'))),
                credential,
            )
            .json(&json!({
                "urls": [url],
                "format": "markdown",
                "extract_depth": "basic"
            })),
            Service::Firecrawl => authorized(
                self.client
                    .post(format!("{}/scrape", self.config.url.trim_end_matches('/'))),
                credential,
            )
            .json(&json!({
                "url": url,
                "formats": ["markdown"],
                "onlyMainContent": true,
                "timeout": 60000,
                // The PDF parser options Firecrawl applies in scrape (ADR-0029).
                "parsers": [{"type": "pdf", "mode": "auto", "pageMarkers": true}],
            })),
        }
    }

    fn redacted_error(&self, value: &str) -> String {
        redacted_urls_message(value, &self.credentials)
    }
}

/// Adds the credential as a bearer token; an anonymous request sends no `Authorization`.
fn authorized(request: RequestBuilder, credential: Option<&Secret>) -> RequestBuilder {
    match credential {
        Some(credential) => request.bearer_auth(credential.expose()),
        None => request,
    }
}

#[derive(Deserialize)]
struct JinaResponse {
    data: JinaData,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JinaData {
    content: String,
    title: Option<String>,
    final_url: Option<String>,
    http_status: Option<u16>,
}

impl JinaResponse {
    fn page(self) -> Result<FetchedPage, Rejection> {
        let data = self.data;
        judge_target_status(data.http_status)?;
        Ok(FetchedPage {
            content: data.content,
            title: present(data.title),
            final_url: present(data.final_url),
        })
    }
}

#[derive(Deserialize)]
struct TavilyResponse {
    results: Vec<TavilyResult>,
    #[serde(default)]
    failed_results: Vec<TavilyFailure>,
}

#[derive(Deserialize)]
struct TavilyResult {
    raw_content: String,
    title: Option<String>,
}

#[derive(Deserialize)]
struct TavilyFailure {
    error: String,
}

impl TavilyResponse {
    /// The first result's content. Tavily reports a page it could not read as a failed result or
    /// as no result at all, never as an empty page.
    fn page(self) -> Result<FetchedPage, Rejection> {
        if let Some(result) = self.results.into_iter().next() {
            return Ok(FetchedPage {
                content: result.raw_content,
                title: present(result.title),
                final_url: None,
            });
        }
        let message = self.failed_results.into_iter().next().map_or_else(
            || "Tavily returned no result for the page".to_owned(),
            |failure| format!("Tavily could not read the page: {}", failure.error),
        );
        Err((AttemptErrorKind::UpstreamRejected, message))
    }
}

/// A scrape answer: the page under `data`, or, with `success` false, Firecrawl's error `code`
/// and reason instead.
#[derive(Deserialize)]
struct FirecrawlResponse {
    data: Option<FirecrawlData>,
    code: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct FirecrawlData {
    markdown: String,
    metadata: Option<FirecrawlMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FirecrawlMetadata {
    title: Option<FirecrawlTitle>,
    url: Option<String>,
    status_code: Option<u16>,
}

/// Firecrawl reports a page with several `<title>` elements as a list of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum FirecrawlTitle {
    One(String),
    Several(Vec<String>),
}

/// The error code of a target whose domain does not resolve.
const FIRECRAWL_DNS_FAILURE: &str = "SCRAPE_DNS_RESOLUTION_ERROR";

impl FirecrawlResponse {
    fn page(self) -> Result<FetchedPage, Rejection> {
        let Some(data) = self.data else {
            let kind = if self.code.as_deref() == Some(FIRECRAWL_DNS_FAILURE) {
                AttemptErrorKind::NotFound
            } else {
                AttemptErrorKind::UpstreamRejected
            };
            let message = present(self.error)
                .or(self.code)
                .unwrap_or_else(|| "Firecrawl returned no page".to_owned());
            return Err((kind, message));
        };
        let metadata = data.metadata.unwrap_or(FirecrawlMetadata {
            title: None,
            url: None,
            status_code: None,
        });
        judge_target_status(metadata.status_code)?;
        let title = match metadata.title {
            Some(FirecrawlTitle::One(title)) => Some(title),
            Some(FirecrawlTitle::Several(titles)) => titles.into_iter().next(),
            None => None,
        };
        Ok(FetchedPage {
            content: data.markdown,
            title: present(title),
            final_url: present(metadata.url),
        })
    }
}

/// `value` unless it is blank.
fn present(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn failure_message(body: &str, status: u16) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .or_else(|| value.get("message"))
                .or_else(|| value.get("error"))
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned)
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| format!("HTTP {status}"));
    truncate_message(&message)
}

#[cfg(test)]
#[path = "web_fetch_tests.rs"]
mod tests;
