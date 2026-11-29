use serde::Serialize;

use super::{DeliveredDoc, ProviderAttempt, Source};

pub(crate) const MIN_FETCH_CONTENT_CHARS: usize = 200;
pub(crate) const DENSITY_MAX_UNIQUE_LINES: usize = 3;
pub(crate) const DENSITY_MAX_CHARS: usize = 500;

#[derive(Clone, Debug)]
/// The non-fatal result of attempting to persist a journal entry.
pub struct JournalOutcome {
    pub status: &'static str,
    pub reference: Option<String>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
/// The operation-specific input echoed in an Exa result.
pub enum ExaInput {
    Search { query: String },
    Similar { url: String },
}

impl ExaInput {
    #[must_use]
    pub fn value(&self) -> &str {
        match self {
            Self::Search { query } => query,
            Self::Similar { url } => url,
        }
    }

    #[must_use]
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Search { .. } => "search",
            Self::Similar { .. } => "similar",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
/// The normalized result of an Exa search or similar-page request.
pub struct ExaOutcome {
    pub provider: &'static str,
    #[serde(flatten)]
    pub input: ExaInput,
    pub results: Vec<Source>,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}

#[derive(Clone, Debug)]
/// The normalized content returned by a Web Fetch provider chain.
pub struct FetchOutcome {
    pub provider: &'static str,
    pub url: String,
    /// The page title, when the provider reports one.
    pub title: Option<String>,
    /// The page's URL after redirects, present only when it differs from `url`.
    pub final_url: Option<String>,
    pub content: String,
    pub attempts: Vec<ProviderAttempt>,
    pub diagnostic: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
/// A fetched page, delivered by file.
pub struct FetchResult {
    pub provider: &'static str,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The page's URL after redirects, present only when it differs from `url`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_url: Option<String>,
    pub doc: DeliveredDoc,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}

impl FetchOutcome {
    /// The page as delivered in `doc`.
    #[must_use]
    pub fn delivered(self, doc: DeliveredDoc) -> FetchResult {
        FetchResult {
            provider: self.provider,
            url: self.url,
            title: self.title,
            final_url: self.final_url,
            doc,
            attempts: self.attempts,
            diagnostic: self.diagnostic,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
/// The normalized URL collection returned by a site-map request.
pub struct MapOutcome {
    pub provider: &'static str,
    pub url: String,
    pub base_url: String,
    pub results: Vec<String>,
    pub response_time: f64,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}
