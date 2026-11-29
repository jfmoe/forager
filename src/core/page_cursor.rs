//! Page Cursors: the request of the next page of a paged operation, bound to the route that
//! issued it.
//!
//! Search, Google Scholar cited-by, and YouTube videos are the paged operations. A cursor is
//! `v1.<route>.<payload>`, and its payload restores the complete request of the page, so only the
//! route that produced the cursor may run it.
//!
//! The no-wildcard rule covers every match in this module, so a new paged operation is a compile
//! error at every site here.
#![deny(clippy::wildcard_enum_match_arm)]

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

use crate::catalog::ProviderId;
use crate::types::{
    NextPage, Platform, PlatformSearchOptions, PlatformSearchRequest, ScholarCitedByRequest,
    YoutubeVideosRequest,
};

use page::{Codec, PageRequest};

const CURSOR_VERSION: &str = "v1";

/// The request of one page of a paged operation.
pub(crate) trait PagedRequest: Codec {
    /// The request with its page position replaced by `page`.
    fn at_page(&self, page: String) -> Self;
}

/// How a paged request travels in a cursor payload; only this module encodes and decodes one.
mod page {
    use serde::{Deserialize, Serialize};

    use crate::catalog::PlatformOperation;
    use crate::types::{
        CITED_BY, Platform, PlatformSearchRequest, ScholarCitedByRequest, VIDEOS,
        YoutubeVideosRequest,
    };

    /// The request of one page of a paged operation; a page cursor encodes it completely. Each
    /// variant denies the other's fields, so a cursor payload decodes as exactly one operation. The
    /// enum is untagged so a search payload is the bare search request.
    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(untagged)]
    pub(crate) enum PageRequest {
        Search(PlatformSearchRequest),
        ScholarCitedBy(ScholarCitedByRequest),
        YoutubeVideos(YoutubeVideosRequest),
    }

    impl PageRequest {
        pub(super) fn platform(&self) -> Platform {
            match self {
                Self::Search(request) => request.options.platform(),
                Self::ScholarCitedBy(_) => Platform::Scholar,
                Self::YoutubeVideos(_) => Platform::Youtube,
            }
        }

        pub(super) fn operation(&self) -> &'static str {
            match self {
                Self::Search(_) => PlatformOperation::Search.as_str(),
                Self::ScholarCitedBy(_) => CITED_BY,
                Self::YoutubeVideos(_) => VIDEOS,
            }
        }
    }

    pub(crate) trait Codec: Sized {
        fn validate(&self) -> Result<(), String>;

        fn into_page(self) -> PageRequest;

        /// The request a page request holds, or `None` when it belongs to another operation.
        fn from_page(page: PageRequest) -> Option<Self>;
    }
}

impl PagedRequest for PlatformSearchRequest {
    fn at_page(&self, page: String) -> Self {
        Self {
            page: Some(page),
            ..self.clone()
        }
    }
}

impl Codec for PlatformSearchRequest {
    fn validate(&self) -> Result<(), String> {
        Self::validate(self)
    }

    fn into_page(self) -> PageRequest {
        PageRequest::Search(self)
    }

    fn from_page(page: PageRequest) -> Option<Self> {
        match page {
            PageRequest::Search(request) => Some(request),
            PageRequest::ScholarCitedBy(_) | PageRequest::YoutubeVideos(_) => None,
        }
    }
}

impl PagedRequest for ScholarCitedByRequest {
    fn at_page(&self, page: String) -> Self {
        Self {
            page: Some(page),
            ..self.clone()
        }
    }
}

impl Codec for ScholarCitedByRequest {
    fn validate(&self) -> Result<(), String> {
        Self::validate(self)
    }

    fn into_page(self) -> PageRequest {
        PageRequest::ScholarCitedBy(self)
    }

    fn from_page(page: PageRequest) -> Option<Self> {
        match page {
            PageRequest::ScholarCitedBy(request) => Some(request),
            PageRequest::Search(_) | PageRequest::YoutubeVideos(_) => None,
        }
    }
}

impl PagedRequest for YoutubeVideosRequest {
    fn at_page(&self, page: String) -> Self {
        Self {
            page: Some(page),
            ..self.clone()
        }
    }
}

impl Codec for YoutubeVideosRequest {
    fn validate(&self) -> Result<(), String> {
        Self::validate(self)
    }

    fn into_page(self) -> PageRequest {
        PageRequest::YoutubeVideos(self)
    }

    fn from_page(page: PageRequest) -> Option<Self> {
        match page {
            PageRequest::YoutubeVideos(request) => Some(request),
            PageRequest::Search(_) | PageRequest::ScholarCitedBy(_) => None,
        }
    }
}

/// How the page of `request` that `route` answered continues: a position becomes the cursor of
/// the next page.
pub(crate) fn next_page<Q: PagedRequest>(
    route: ProviderId,
    request: &Q,
    next: NextPage,
) -> NextPage {
    match next {
        NextPage::Position(position) => {
            NextPage::Position(position.map(|page| encode(route, request.at_page(page))))
        }
        NextPage::Unresumable(has_more) => NextPage::Unresumable(has_more),
    }
}

/// Encodes the cursor of the page `request` asks for, which only `route` may run. The payload
/// leaves out every search option at its default, which decoding restores.
pub(crate) fn encode<Q: PagedRequest>(route: ProviderId, request: Q) -> String {
    let page = request.into_page();
    let mut payload =
        serde_json::to_value(&page).expect("a page request always serializes to JSON");
    if let PageRequest::Search(request) = &page
        && let Some(options) = payload.get_mut("options").and_then(Value::as_object_mut)
    {
        let defaults =
            serde_json::to_value(PlatformSearchOptions::defaults(request.options.platform()))
                .expect("search options always serialize to JSON");
        options.retain(|key, value| key == "platform" || defaults.get(key) != Some(value));
    }
    let payload = payload.to_string();
    format!(
        "{CURSOR_VERSION}.{}.{}",
        route.name(),
        URL_SAFE_NO_PAD.encode(payload)
    )
}

/// Decodes a cursor of `platform`'s `operation`: the route that issued it, and the complete
/// request of its page.
///
/// # Errors
///
/// Returns why the cursor cannot run: it cannot be decoded, another operation issued it, or its
/// request is invalid.
pub(crate) fn decode<Q: PagedRequest>(
    cursor: &str,
    platform: Platform,
    operation: &'static str,
) -> Result<(ProviderId, Q), String> {
    let (route, page) = decode_cursor(cursor)?;
    let owner = (page.platform(), page.operation());
    let request = Q::from_page(page)
        .filter(|_| owner == (platform, operation))
        .ok_or_else(|| {
            format!(
                "the cursor belongs to {} {}, not {platform} {operation}",
                owner.0, owner.1
            )
        })?;
    request
        .validate()
        .map_err(|error| format!("invalid cursor: {error}"))?;
    Ok((route, request))
}

fn decode_cursor(cursor: &str) -> Result<(ProviderId, PageRequest), String> {
    let mut parts = cursor.splitn(3, '.');
    let (Some(version), Some(route), Some(payload)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err("the cursor cannot be decoded; search again without --cursor".into());
    };
    if version != CURSOR_VERSION {
        return Err(format!(
            "unsupported cursor version `{version}`; search again without --cursor"
        ));
    }
    let route = ProviderId::parse(route)
        .ok_or_else(|| format!("the cursor names unknown route `{route}`"))?;
    let request = URL_SAFE_NO_PAD
        .decode(payload)
        .ok()
        .and_then(|payload| serde_json::from_slice::<PageRequest>(&payload).ok())
        .ok_or("the cursor cannot be decoded; search again without --cursor")?;
    Ok((route, request))
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::{Value, json};

    use super::{PageRequest, decode, decode_cursor, encode};
    use crate::catalog::{PlatformOperation, ProviderId};
    use crate::types::{
        ArxivSearchOptions, CITED_BY, Platform, PlatformSearchOptions, PlatformSearchRequest,
        PolymarketSearchOptions, ScholarCitedByRequest,
    };

    const SEARCH: &str = PlatformOperation::Search.as_str();

    fn request() -> PlatformSearchRequest {
        PlatformSearchRequest {
            query: "dark matter".into(),
            limit: 5,
            options: PlatformSearchOptions::Arxiv(ArxivSearchOptions {
                categories: vec!["cs.AI".into()],
                ..ArxivSearchOptions::default()
            }),
            page: Some("10".into()),
        }
    }

    #[test]
    fn a_cursor_restores_the_route_and_the_complete_request() {
        let polymarket = PlatformSearchRequest {
            query: "fed rate".into(),
            limit: 3,
            options: PlatformSearchOptions::Polymarket(PolymarketSearchOptions {
                include_closed: true,
            }),
            page: Some("2".into()),
        };

        for (route, prefix, request) in [
            (ProviderId::ArxivApi, "v1.arxiv_api.", request()),
            (ProviderId::PolymarketApi, "v1.polymarket_api.", polymarket),
        ] {
            let cursor = encode(route, request.clone());

            let decoded = decode_cursor(&cursor);

            assert_eq!(
                (cursor.starts_with(prefix), decoded),
                (true, Ok((route, PageRequest::Search(request))))
            );
        }
    }

    #[test]
    fn a_cursor_leaves_out_every_option_at_its_default() {
        let payload = |cursor: String| {
            let payload = cursor.rsplit('.').next().expect("payload").to_owned();
            URL_SAFE_NO_PAD
                .decode(payload)
                .ok()
                .and_then(|payload| serde_json::from_slice::<Value>(&payload).ok())
        };
        let (_, cited_by) = decode::<ScholarCitedByRequest>(
            &cited_by_cursor(&json!({"sort": "relevance"})),
            Platform::Scholar,
            CITED_BY,
        )
        .expect("a cited-by cursor");

        let payloads = [
            payload(encode(ProviderId::ArxivApi, request())),
            payload(encode(ProviderId::Serpapi, cited_by)),
        ];

        assert_eq!(
            payloads,
            [
                Some(json!({
                    "query": "dark matter",
                    "limit": 5,
                    "options": {"platform": "arxiv", "categories": ["cs.AI"]},
                    "page": "10",
                })),
                Some(json!({"cited": 18_208_131_694_456_651_388_u64, "limit": 20, "page": "20"})),
            ]
        );
    }

    #[test]
    fn malformed_cursors_are_rejected() {
        let valid = encode(ProviderId::ArxivApi, request());
        let payload = valid.rsplit('.').next().expect("payload");
        let results = [
            "garbage".to_owned(),
            format!("v2.arxiv_api.{payload}"),
            format!("v1.unknown_route.{payload}"),
            "v1.arxiv_api.not-base64!".to_owned(),
            "v1.arxiv_api.e30".to_owned(),
        ]
        .map(|cursor| decode_cursor(&cursor).err());

        assert_eq!(
            results,
            [
                Some("the cursor cannot be decoded; search again without --cursor".into()),
                Some("unsupported cursor version `v2`; search again without --cursor".into()),
                Some("the cursor names unknown route `unknown_route`".into()),
                Some("the cursor cannot be decoded; search again without --cursor".into()),
                Some("the cursor cannot be decoded; search again without --cursor".into()),
            ]
        );
    }

    /// A cursor of `route` whose payload is `request` as written.
    fn cursor_of(route: &str, request: &Value) -> String {
        format!("v1.{route}.{}", URL_SAFE_NO_PAD.encode(request.to_string()))
    }

    fn scholar_search_cursor(fields: &Value) -> String {
        let mut request = json!({"query": "momentum", "limit": 20, "options": {"platform": "scholar"}, "page": "20"});
        request["options"]
            .as_object_mut()
            .expect("options")
            .extend(fields.as_object().expect("option fields").clone());
        cursor_of("serpapi", &request)
    }

    fn cited_by_cursor(fields: &Value) -> String {
        let mut request =
            json!({"cited": 18_208_131_694_456_651_388_u64, "limit": 20, "page": "20"});
        request
            .as_object_mut()
            .expect("request")
            .extend(fields.as_object().expect("request fields").clone());
        cursor_of("serpapi", &request)
    }

    #[test]
    fn a_cursor_runs_only_as_the_platform_operation_that_issued_it() {
        let arxiv = cursor_of(
            "arxiv_api",
            &json!({"query": "x", "limit": 2, "options": {"platform": "arxiv"}, "page": "2"}),
        );
        let refusals = [
            decode::<ScholarCitedByRequest>(
                &scholar_search_cursor(&json!({})),
                Platform::Scholar,
                CITED_BY,
            )
            .err(),
            decode::<PlatformSearchRequest>(
                &cited_by_cursor(&json!({})),
                Platform::Scholar,
                SEARCH,
            )
            .err(),
            decode::<PlatformSearchRequest>(&cited_by_cursor(&json!({})), Platform::Arxiv, SEARCH)
                .err(),
            decode::<PlatformSearchRequest>(&arxiv, Platform::Ssrn, SEARCH).err(),
        ];

        assert_eq!(
            refusals,
            [
                "the cursor belongs to scholar search, not scholar cited_by",
                "the cursor belongs to scholar cited_by, not scholar search",
                "the cursor belongs to scholar cited_by, not arxiv search",
                "the cursor belongs to arxiv search, not ssrn search",
            ]
            .map(|message| Some(message.to_owned()))
        );
    }

    #[test]
    fn a_cursor_whose_request_breaks_the_rules_of_its_operation_is_refused() {
        let refusals = [
            decode::<PlatformSearchRequest>(
                &scholar_search_cursor(&json!({"year_from": 2025, "year_to": 2024})),
                Platform::Scholar,
                SEARCH,
            )
            .err(),
            decode::<ScholarCitedByRequest>(
                &cited_by_cursor(&json!({"sort": "date", "year_from": 2020})),
                Platform::Scholar,
                CITED_BY,
            )
            .err(),
        ];

        assert_eq!(
            refusals,
            [
                "invalid cursor: --year-from must not be later than --year-to",
                "invalid cursor: --sort date cannot be combined with --year-from or --year-to",
            ]
            .map(|message| Some(message.to_owned()))
        );
    }

    #[test]
    fn a_cursor_with_a_field_its_operation_does_not_have_cannot_be_decoded() {
        let refusal = decode::<ScholarCitedByRequest>(
            &cited_by_cursor(&json!({"review_only": true})),
            Platform::Scholar,
            CITED_BY,
        );

        assert_eq!(
            refusal.err().as_deref(),
            Some("the cursor cannot be decoded; search again without --cursor")
        );
    }
}
