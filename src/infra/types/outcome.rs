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
/// The normalized result of an Exa search or similar-page request.
pub struct ExaOutcome {
    pub provider: &'static str,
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
    /// The site root the provider mapped.
    pub base_url: String,
    pub results: Vec<String>,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ExaOutcome, MapOutcome};
    use crate::types::Source;

    #[test]
    fn a_site_map_carries_the_site_and_its_urls_without_echoing_the_request() {
        let map = MapOutcome {
            provider: "tavily",
            base_url: "https://docs.example.com".into(),
            results: vec!["https://docs.example.com/guide".into()],
            attempts: Vec::new(),
            diagnostic: None,
        };

        assert_eq!(
            serde_json::to_value(map).expect("a map serializes"),
            json!({
                "provider": "tavily",
                "base_url": "https://docs.example.com",
                "results": ["https://docs.example.com/guide"],
            })
        );
    }

    #[test]
    fn an_exa_result_echoes_no_request() {
        let found = ExaOutcome {
            provider: "exa",
            results: vec![Source {
                title: "The Go Programming Language".into(),
                url: "https://go.dev/".into(),
                published_date: None,
                author: None,
                text: None,
                highlights: Vec::new(),
                id: None,
            }],
            attempts: Vec::new(),
            diagnostic: None,
        };

        assert_eq!(
            serde_json::to_value(found).expect("a result serializes"),
            json!({
                "provider": "exa",
                "results": [{"title": "The Go Programming Language", "url": "https://go.dev/"}],
            })
        );
    }
}
