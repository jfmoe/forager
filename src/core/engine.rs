use std::collections::HashSet;

use reqwest::Client;

use crate::chain::{
    self, BudgetPolicy, ChainSettings, ChainStep, StepIdentity, StepRejection, StepSuccess,
    StepVerdict,
};
use crate::config::{
    DocsSearchRuntimeConfig, MainSearchRuntimeConfig, SeamEntry, WebFetchRuntimeConfig,
    WebSearchRuntimeConfig,
};
use crate::net::RetryPolicy;
use crate::providers::{self, FetchRequest, MainSearchRequest};
use crate::redact::redact_url;
use crate::types::ProviderError;
use crate::types::{
    AttemptErrorKind, AttemptTarget, DENSITY_MAX_CHARS, DENSITY_MAX_UNIQUE_LINES, Deadline,
    DocumentationSearchOutcome, FallbackPolicy, FetchOutcome, MIN_FETCH_CONTENT_CHARS,
    SearchOutcome, SupplementalSearchOutcome,
};

pub(crate) const FANOUT_CONCURRENCY: usize = 4;

#[derive(Clone)]
pub(crate) struct CapabilityExecution {
    pub(crate) fallback: FallbackPolicy,
    pub(crate) client: Client,
    pub(crate) retry_policy: RetryPolicy,
    pub(crate) deadline: Deadline,
}

fn provider_steps<C>(entries: Vec<SeamEntry<C>>) -> Vec<ChainStep<(providers::ProviderId, C)>> {
    entries
        .into_iter()
        .map(|entry| {
            let (id, config, configured) = entry.into_parts();
            ChainStep {
                context: (id, config),
                configured,
            }
        })
        .collect()
}

fn provider_identity<C>(context: &(providers::ProviderId, C)) -> StepIdentity {
    StepIdentity {
        provider: context.0.name(),
        model: None,
        endpoint_host: None,
    }
}

fn provider_chain_settings<C>(
    seam: &'static str,
    budget_policy: BudgetPolicy,
    fallback_off: bool,
    exhausted_message: &'static str,
) -> ChainSettings<'static, (providers::ProviderId, C)> {
    ChainSettings {
        target: AttemptTarget::seam(seam),
        budget_policy,
        fallback_off,
        diagnostic_merge: chain::DiagnosticMerge::Join,
        terminal: chain::TerminalPolicy::ChainWide { exhausted_message },
        identity: &provider_identity::<C>,
    }
}

fn web_fetch_chain_settings<C>() -> ChainSettings<'static, (providers::ProviderId, C)> {
    provider_chain_settings(
        "web_fetch",
        BudgetPolicy::SlicedEven {
            skipped_message: "skipped to preserve fallback deadline budget",
        },
        false,
        "web fetch deadline elapsed",
    )
}

impl CapabilityExecution {
    pub(crate) fn new(
        fallback: FallbackPolicy,
        client: Client,
        retry_policy: RetryPolicy,
        deadline: Deadline,
    ) -> Self {
        Self {
            fallback,
            client,
            retry_policy,
            deadline,
        }
    }
}

/// Supplemental capability results gathered alongside main search, merged once main search ends.
pub(crate) fn known_urls(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    let mut offset = 0;
    while let Some(start) = next_url_start(&query[offset..]).map(|start| offset + start) {
        let value = &query[start..];
        let end = value.find(url_boundary).unwrap_or(value.len());
        let value = value[..end].trim_end_matches(['.', '!', '?', ':']);
        if reqwest::Url::parse(value).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
            && seen.insert(value.to_owned())
        {
            urls.push(value.to_owned());
        }
        offset = start + end;
    }
    urls
}

fn next_url_start(value: &str) -> Option<usize> {
    match (value.find("http://"), value.find("https://")) {
        (Some(http), Some(https)) => Some(http.min(https)),
        (Some(http), None) => Some(http),
        (None, Some(https)) => Some(https),
        (None, None) => None,
    }
}

fn url_boundary(character: char) -> bool {
    character.is_whitespace()
        || matches!(
            character,
            '"' | '\''
                | '<'
                | '>'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | ';'
                | '，'
                | '；'
                | '：'
                | '。'
                | '！'
                | '？'
                | '、'
        )
}

/// Runs the main-search chain. A model override goes to the first backend the chain runs, after
/// skipped unconfigured entries; every later backend uses its configured model.
pub(crate) async fn search(
    mut request: MainSearchRequest,
    config: MainSearchRuntimeConfig,
    fallback: FallbackPolicy,
    client: Client,
    retry_policy: RetryPolicy,
    deadline: Deadline,
) -> Result<SearchOutcome, ProviderError> {
    let mut head_model = request.model.take();
    let step = chain::run_chain(
        provider_steps(config.into_entries()),
        provider_chain_settings(
            "main_search",
            BudgetPolicy::PrimaryFirst,
            !fallback.allows_fallback(),
            "main search deadline elapsed",
        ),
        deadline,
        |(_, provider_config), provider_deadline| {
            let client = client.clone();
            let request = MainSearchRequest {
                model: head_model.take(),
                ..request.clone()
            };
            async move {
                match providers::build_main_search(
                    provider_config,
                    client,
                    retry_policy,
                    provider_deadline,
                )
                .search(request)
                .await
                {
                    Ok(mut outcome) => StepVerdict::Accepted(StepSuccess {
                        attempts: std::mem::take(&mut outcome.attempts),
                        diagnostic: outcome.diagnostic.take(),
                        value: outcome,
                    }),
                    Err(error) => StepVerdict::Failed(error),
                }
            }
        },
    )
    .await?;
    let mut outcome = step.value;
    outcome.attempts = step.attempts;
    outcome.diagnostic = step.diagnostic;
    Ok(outcome)
}

pub(crate) async fn fetch(
    request: FetchRequest,
    config: WebFetchRuntimeConfig,
    client: Client,
    retry_policy: RetryPolicy,
    deadline: Deadline,
) -> Result<FetchOutcome, ProviderError> {
    let pdf = is_pdf(&request.url);
    let step = chain::run_chain(
        provider_steps(config.into_entries()),
        web_fetch_chain_settings(),
        deadline,
        |(id, provider_config), provider_deadline| {
            let client = client.clone();
            let request = request.clone();
            async move {
                match providers::build_web_fetch(
                    id,
                    provider_config,
                    client,
                    retry_policy,
                    provider_deadline,
                )
                .fetch(&request)
                .await
                {
                    Ok(mut outcome) => match content_failure(&outcome.content, pdf) {
                        Some((kind, message)) => StepVerdict::QualityRejected(StepRejection {
                            attempts: outcome.attempts,
                            diagnostic: outcome.diagnostic,
                            kind,
                            message,
                        }),
                        None => StepVerdict::Accepted(StepSuccess {
                            attempts: std::mem::take(&mut outcome.attempts),
                            diagnostic: outcome.diagnostic.take(),
                            value: outcome,
                        }),
                    },
                    Err(error) => StepVerdict::Failed(error),
                }
            }
        },
    )
    .await?;
    let page = step.value;
    let url = redact_url(&request.url);
    let final_url = page
        .final_url
        .map(|final_url| redact_url(&final_url))
        .filter(|final_url| *final_url != url);
    Ok(FetchOutcome {
        provider: page.provider,
        url,
        title: page.title,
        final_url,
        content: page.content,
        attempts: step.attempts,
        diagnostic: step.diagnostic,
    })
}

pub(crate) async fn supplemental_web_search(
    query: &str,
    limit: u16,
    config: WebSearchRuntimeConfig,
    execution: CapabilityExecution,
) -> Result<SupplementalSearchOutcome, ProviderError> {
    let fallback_off = !execution.fallback.allows_fallback();
    let step = chain::run_chain(
        provider_steps(config.into_entries()),
        provider_chain_settings(
            "web_search",
            BudgetPolicy::SlicedEven {
                skipped_message: "skipped to preserve fallback deadline budget",
            },
            fallback_off,
            "supplemental web search has no executable provider",
        ),
        execution.deadline,
        |(id, provider_config), deadline| {
            let client = execution.client.clone();
            async move {
                match providers::build_web_search(
                    id,
                    provider_config,
                    client,
                    execution.retry_policy,
                    deadline,
                )
                .search(query, limit)
                .await
                {
                    Ok(outcome) => {
                        let success = StepSuccess {
                            value: outcome.sources,
                            attempts: outcome.attempts,
                            diagnostic: outcome.diagnostic,
                        };
                        if success.value.is_empty() {
                            StepVerdict::LegitimateEmpty(success)
                        } else {
                            StepVerdict::Accepted(success)
                        }
                    }
                    Err(error) => StepVerdict::Failed(error),
                }
            }
        },
    )
    .await?;
    Ok(SupplementalSearchOutcome {
        sources: step.value,
        attempts: step.attempts,
        diagnostic: step.diagnostic,
    })
}

pub(crate) async fn documentation_search(
    query: &str,
    limit: u16,
    config: DocsSearchRuntimeConfig,
    execution: CapabilityExecution,
) -> Result<DocumentationSearchOutcome, ProviderError> {
    let step = chain::run_chain(
        provider_steps(config.into_entries()),
        provider_chain_settings(
            "docs_search",
            BudgetPolicy::SlicedEven {
                skipped_message: "skipped to preserve fallback deadline budget",
            },
            !execution.fallback.allows_fallback(),
            "documentation search has no executable provider",
        ),
        execution.deadline,
        |(_, provider_config), deadline| {
            let client = execution.client.clone();
            async move {
                match providers::build_docs_search(
                    provider_config,
                    client,
                    execution.retry_policy,
                    deadline,
                )
                .search(query, limit)
                .await
                {
                    Ok(outcome) => {
                        if outcome.candidate_sources.is_empty() {
                            StepVerdict::QualityRejected(StepRejection {
                                attempts: outcome.attempts,
                                diagnostic: outcome.diagnostic,
                                kind: AttemptErrorKind::FilteredOrTruncated,
                                message: "documentation search returned no consumable source"
                                    .into(),
                            })
                        } else {
                            StepVerdict::Accepted(StepSuccess {
                                value: outcome.candidate_sources,
                                attempts: outcome.attempts,
                                diagnostic: outcome.diagnostic,
                            })
                        }
                    }
                    Err(error) => StepVerdict::Failed(error),
                }
            }
        },
    )
    .await?;
    Ok(DocumentationSearchOutcome {
        candidate_sources: step.value,
        attempts: step.attempts,
        diagnostic: step.diagnostic,
    })
}

/// The content failure of a fetched body: none at all, or too little to be the page.
fn content_failure(content: &str, pdf: bool) -> Option<(AttemptErrorKind, String)> {
    let content = content.trim();
    if content.is_empty() {
        return Some((
            AttemptErrorKind::EmptyContent,
            "the provider extracted no content".to_owned(),
        ));
    }
    is_thin_content(content, pdf).then(|| {
        (
            AttemptErrorKind::ThinContent,
            format!(
                "extracted content is too thin ({} characters)",
                content.chars().count()
            ),
        )
    })
}

fn is_thin_content(content: &str, pdf: bool) -> bool {
    let character_count = content.chars().count();
    if character_count < MIN_FETCH_CONTENT_CHARS {
        return true;
    }
    if pdf {
        return false;
    }
    let unique_lines = content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<HashSet<_>>()
        .len();
    unique_lines <= DENSITY_MAX_UNIQUE_LINES && character_count < DENSITY_MAX_CHARS
}

fn is_pdf(url: &str) -> bool {
    providers::is_pdf_url(url)
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
