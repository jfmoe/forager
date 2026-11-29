use serde::{Serialize, Serializer};

use super::{Capability, ProviderAttempt};

#[derive(Clone, Debug)]
/// A normalized source returned by a search provider. Its title is left out when it is empty or
/// only repeats the URL.
pub struct Source {
    pub title: String,
    pub url: String,
    pub published_date: Option<String>,
    pub author: Option<String>,
    pub text: Option<String>,
    pub highlights: Vec<String>,
    pub id: Option<String>,
}

impl Source {
    /// A source with only a title and a URL.
    #[must_use]
    pub fn new(title: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            url: url.into(),
            published_date: None,
            author: None,
            text: None,
            highlights: Vec::new(),
            id: None,
        }
    }
}

impl Serialize for Source {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Shown<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            title: Option<&'a str>,
            url: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            published_date: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            author: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            text: Option<&'a str>,
            #[serde(skip_serializing_if = "<[String]>::is_empty")]
            highlights: &'a [String],
        }
        Shown {
            title: distinct_title(Some(&self.title), &self.url),
            url: &self.url,
            published_date: self.published_date.as_deref(),
            author: self.author.as_deref(),
            text: self.text.as_deref(),
            highlights: &self.highlights,
        }
        .serialize(serializer)
    }
}

/// A title worth showing beside `url`: neither empty nor the URL itself.
fn distinct_title<'a>(title: Option<&'a str>, url: &str) -> Option<&'a str> {
    title.filter(|title| !title.trim().is_empty() && *title != url)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
struct CandidateUrl(String);

impl CandidateUrl {
    fn parse(value: String) -> Option<Self> {
        reqwest::Url::parse(&value)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
            .map(|_| Self(value))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ExaCandidateData {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    highlights: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    published_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
}

impl ExaCandidateData {
    fn is_empty(&self) -> bool {
        self.id.is_none()
            && self.highlights.is_empty()
            && self.published_date.is_none()
            && self.author.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
/// A non-primary search result that callers can evaluate before fetching its content.
pub struct SearchCandidate {
    provider: &'static str,
    capability: Capability,
    title: Option<String>,
    url: CandidateUrl,
    summary: Option<String>,
    /// What only the provider reports; absent when it reports nothing more.
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_data: Option<ExaCandidateData>,
}

impl SearchCandidate {
    /// Builds the candidate that `provider` found through `capability` from a normalized
    /// `source`, or `None` when the source has no HTTP(S) URL.
    #[must_use]
    pub fn from_source(
        source: Source,
        provider: &'static str,
        capability: Capability,
    ) -> Option<Self> {
        let Source {
            title,
            url,
            text,
            highlights,
            ..
        } = source;
        Some(Self {
            provider,
            capability,
            title: distinct_title(Some(&title), &url).map(str::to_owned),
            url: CandidateUrl::parse(url)?,
            summary: text
                .or_else(|| highlights.into_iter().next())
                .filter(|summary| !summary.trim().is_empty()),
            provider_data: None,
        })
    }

    pub(crate) fn from_exa_source(source: Source) -> Option<Self> {
        let Source {
            title,
            url,
            published_date,
            author,
            highlights,
            id,
            ..
        } = source;
        let summary = highlights
            .first()
            .filter(|summary| !summary.trim().is_empty())
            .cloned();
        let data = ExaCandidateData {
            id,
            highlights,
            published_date,
            author,
        };
        Some(Self {
            provider: "exa",
            capability: Capability::DocsSearch,
            title: distinct_title(Some(&title), &url).map(str::to_owned),
            url: CandidateUrl::parse(url)?,
            summary,
            provider_data: (!data.is_empty()).then_some(data),
        })
    }

    /// Builds the content preview candidate that `provider` fetched from `url`, or `None` when
    /// `url` is not HTTP(S).
    #[must_use]
    pub fn from_web_fetch(provider: &'static str, url: String, summary: String) -> Option<Self> {
        Some(Self {
            provider,
            capability: Capability::WebFetch,
            title: None,
            url: CandidateUrl::parse(url)?,
            summary: Some(summary),
            provider_data: None,
        })
    }

    /// Returns the provider that discovered this candidate.
    #[must_use]
    pub fn provider(&self) -> &'static str {
        self.provider
    }

    /// Returns the provider-native title when one was supplied.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Returns the candidate's HTTP(S) URL.
    #[must_use]
    pub fn url(&self) -> &str {
        self.url.0.as_str()
    }

    /// Returns the provider-native summary when one was supplied.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }
}

#[derive(Clone, Debug, Serialize)]
/// The normalized result of a search, including enrichment and capability coverage.
pub struct SearchOutcome {
    #[serde(skip)]
    pub provider: &'static str,
    pub answer: String,
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_sources: Vec<SearchCandidate>,
    #[serde(skip)]
    pub capabilities: Vec<Capability>,
    /// The requested capabilities that could not run; absent when every one ran.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub capability_gaps: Vec<CapabilityGap>,
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
/// An advisory record that a requested capability could not be executed.
pub struct CapabilityGap {
    pub capability: Capability,
    pub reason: &'static str,
    pub providers_skipped: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct SupplementalSearchOutcome {
    pub(crate) sources: Vec<Source>,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct DocumentationSearchOutcome {
    pub(crate) candidate_sources: Vec<SearchCandidate>,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{SearchCandidate, SearchOutcome, Source};
    use crate::types::Capability;

    fn json_of(value: impl serde::Serialize) -> Value {
        serde_json::to_value(value).expect("serializes")
    }

    #[test]
    fn a_title_that_only_repeats_the_url_is_left_out() {
        let url = "https://www.rust-lang.org/";
        let candidate =
            SearchCandidate::from_source(Source::new(url, url), "tavily", Capability::WebSearch)
                .expect("an HTTP candidate");

        assert_eq!(
            (
                json_of(Source::new(url, url)),
                json_of(Source::new("Rust", url)),
                json_of(candidate).get("title").cloned(),
            ),
            (
                json!({"url": url}),
                json!({"title": "Rust", "url": url}),
                Some(Value::Null)
            )
        );
    }

    #[test]
    fn an_extra_source_without_provider_data_carries_none() {
        let url = "https://doc.rust-lang.org/";
        let mut exa = Source::new("Docs", url);
        exa.id = Some(url.into());
        let candidates = [
            SearchCandidate::from_source(Source::new("Docs", url), "tavily", Capability::WebSearch),
            SearchCandidate::from_exa_source(Source::new("Docs", url)),
            SearchCandidate::from_exa_source(exa),
        ]
        .map(|candidate| {
            json_of(candidate.expect("an HTTP candidate"))
                .get("provider_data")
                .cloned()
        });

        assert_eq!(candidates, [None, None, Some(json!({"id": url}))]);
    }

    #[test]
    fn a_search_reports_capability_gaps_only_when_there_is_one() {
        let outcome = SearchOutcome {
            provider: "xai",
            answer: "An answer.".into(),
            sources: Vec::new(),
            extra_sources: Vec::new(),
            capabilities: Vec::new(),
            capability_gaps: Vec::new(),
            attempts: Vec::new(),
            diagnostic: None,
        };

        assert_eq!(
            json_of(outcome),
            json!({"answer": "An answer.", "sources": []})
        );
    }
}
