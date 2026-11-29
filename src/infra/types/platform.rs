//! Shared platform shapes: identities, references, search options, items, and result pages.
//!
//! Each platform's own shapes live in its own module and join the shared enums here as one
//! variant.

use std::borrow::Cow;
use std::fmt;

use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use thiserror::Error;

use super::ProviderAttempt;
use super::body::Body;
use super::document::DeliveredDoc;
use super::platform_arxiv::{ArxivItemData, ArxivRef, ArxivSearchOptions};
use super::platform_hn::{HnItemData, HnRef, HnSearchOptions};
use super::platform_polymarket::{PolymarketItemData, PolymarketRef, PolymarketSearchOptions};
use super::platform_reddit::{RedditItemData, RedditRef, RedditSearchOptions};
use super::platform_scholar::{ScholarItemData, ScholarRef, ScholarSearchOptions};
use super::platform_ssrn::{SsrnItemData, SsrnRef};
use super::platform_ssrn_search::SsrnSearchOptions;
use super::platform_x::{XAskRequest, XAskResult, XPostData, XRef, XSearchOptions};
use super::platform_xiaohongshu::{
    AccessToken, XiaohongshuItemData, XiaohongshuNoteData, XiaohongshuRef, XiaohongshuSearchOptions,
};
use super::platform_xiaohongshu_comments::{XiaohongshuCommentsPage, XiaohongshuCommentsRequest};
use super::platform_youtube::{
    YoutubeFetchOptions, YoutubeItemData, YoutubeRef, YoutubeSearchOptions,
};
use super::platform_youtube_comments::{YoutubeCommentsPage, YoutubeCommentsRequest};
use super::platform_youtube_model::{YoutubeAskRequest, YoutubeAskResult};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
/// A built-in external content source with its own identity space.
pub enum Platform {
    /// The arXiv preprint server.
    Arxiv,
    /// The Social Science Research Network (SSRN).
    Ssrn,
    /// Google Scholar, an index of papers across publishers.
    Scholar,
    /// Xiaohongshu (小红书), a social platform of user notes.
    Xiaohongshu,
    /// X (formerly Twitter), a social platform of short posts.
    X,
    /// Hacker News, a technology news and discussion site.
    Hn,
    /// YouTube, a video platform.
    Youtube,
    /// Polymarket, a prediction market.
    Polymarket,
    /// Reddit, a site of community discussions.
    Reddit,
}

impl Platform {
    /// Every built-in platform.
    pub const ALL: [Self; 9] = [
        Self::Arxiv,
        Self::Ssrn,
        Self::Scholar,
        Self::Xiaohongshu,
        Self::X,
        Self::Hn,
        Self::Youtube,
        Self::Polymarket,
        Self::Reddit,
    ];

    /// Returns the stable platform identifier used by commands and configuration.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Arxiv => "arxiv",
            Self::Ssrn => "ssrn",
            Self::Scholar => "scholar",
            Self::Xiaohongshu => "xiaohongshu",
            Self::X => "x",
            Self::Hn => "hn",
            Self::Youtube => "youtube",
            Self::Polymarket => "polymarket",
            Self::Reddit => "reddit",
        }
    }

    #[cfg(test)]
    /// Returns every entity kind the platform's refs name.
    pub(crate) const fn kinds(self) -> &'static [&'static str] {
        match self {
            Self::Arxiv | Self::Ssrn | Self::Scholar => &["paper"],
            Self::Xiaohongshu => &["note"],
            Self::X | Self::Reddit => &["post"],
            Self::Hn => &["item"],
            Self::Youtube => &["video", "playlist", "channel"],
            Self::Polymarket => &["event", "market"],
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// How much of a platform item a result carries; each platform defines what each depth means.
pub enum ContentDepth {
    /// Bibliographic information only, without an abstract.
    Metadata,
    /// A short excerpt.
    Snippet,
    /// Metadata and the author-written summary, never the full text.
    Abstract,
    /// The complete body.
    FullText,
    /// A post together with its conversation.
    Thread,
}

impl ContentDepth {
    /// Returns the stable depth identifier used by commands and output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Snippet => "snippet",
            Self::Abstract => "abstract",
            Self::FullText => "full_text",
            Self::Thread => "thread",
        }
    }
}

#[derive(Debug, Error)]
/// An input that is not a recognizable reference or original URL for the platform.
pub struct PlatformRefError {
    pub(super) platform: Platform,
    /// The input to echo, or `None` for a platform whose URLs may carry an access token.
    pub(super) input: Option<String>,
    pub(super) hint: Cow<'static, str>,
}

impl fmt::Display for PlatformRefError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "unrecognized {} reference", self.platform)?;
        if let Some(input) = &self.input {
            write!(formatter, " `{input}`")?;
        }
        write!(formatter, "; {}", self.hint)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// The typed identity of a platform entity.
///
/// The display form is the ref string, such as `arxiv:2401.01234v2`. Parsing the canonical URL
/// of a ref returns the same ref.
pub enum PlatformRef {
    /// An arXiv paper.
    Arxiv(ArxivRef),
    /// An SSRN paper.
    Ssrn(SsrnRef),
    /// A Google Scholar paper cluster.
    Scholar(ScholarRef),
    /// A Xiaohongshu note.
    Xiaohongshu(XiaohongshuRef),
    /// An X post.
    X(XRef),
    /// A Hacker News item.
    Hn(HnRef),
    /// A YouTube video, playlist, or channel.
    Youtube(YoutubeRef),
    /// A Polymarket event or market.
    Polymarket(PolymarketRef),
    /// A Reddit post.
    Reddit(RedditRef),
}

impl PlatformRef {
    /// Parses a ref string or an original platform URL without any network access.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformRefError`] when the input is not recognizable for `platform`.
    pub fn parse(platform: Platform, input: &str) -> Result<Self, PlatformRefError> {
        match platform {
            Platform::Arxiv => ArxivRef::parse(input).map(Self::Arxiv),
            Platform::Ssrn => SsrnRef::parse(input).map(Self::Ssrn),
            Platform::Scholar => ScholarRef::parse(input).map(Self::Scholar),
            Platform::Xiaohongshu => XiaohongshuRef::parse(input).map(Self::Xiaohongshu),
            Platform::X => XRef::parse(input).map(Self::X),
            Platform::Hn => HnRef::parse(input).map(Self::Hn),
            Platform::Youtube => YoutubeRef::parse(input).map(Self::Youtube),
            Platform::Polymarket => PolymarketRef::parse(input).map(Self::Polymarket),
            Platform::Reddit => RedditRef::parse(input).map(Self::Reddit),
        }
    }

    /// Returns the platform that owns this identity.
    #[must_use]
    pub const fn platform(&self) -> Platform {
        match self {
            Self::Arxiv(_) => Platform::Arxiv,
            Self::Ssrn(_) => Platform::Ssrn,
            Self::Scholar(_) => Platform::Scholar,
            Self::Xiaohongshu(_) => Platform::Xiaohongshu,
            Self::X(_) => Platform::X,
            Self::Hn(_) => Platform::Hn,
            Self::Youtube(_) => Platform::Youtube,
            Self::Polymarket(_) => Platform::Polymarket,
            Self::Reddit(_) => Platform::Reddit,
        }
    }

    #[cfg(test)]
    /// Returns the platform-owned entity kind of this ref; a platform may have several.
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Arxiv(_) | Self::Ssrn(_) | Self::Scholar(_) => "paper",
            Self::Xiaohongshu(_) => "note",
            Self::X(_) | Self::Reddit(_) => "post",
            Self::Hn(_) => "item",
            Self::Youtube(reference) => reference.kind().as_str(),
            Self::Polymarket(reference) => reference.kind().as_str(),
        }
    }

    /// Returns the canonical URL; it carries a version only when the ref does.
    #[must_use]
    pub fn canonical_url(&self) -> String {
        match self {
            Self::Arxiv(reference) => reference.canonical_url(),
            Self::Ssrn(reference) => reference.canonical_url(),
            Self::Scholar(reference) => reference.canonical_url(),
            Self::Xiaohongshu(reference) => reference.canonical_url(),
            Self::X(reference) => reference.canonical_url(),
            Self::Hn(reference) => reference.canonical_url(),
            Self::Youtube(reference) => reference.canonical_url(),
            Self::Polymarket(reference) => reference.canonical_url(),
            Self::Reddit(reference) => reference.canonical_url(),
        }
    }
}

impl fmt::Display for PlatformRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Arxiv(reference) => write!(formatter, "arxiv:{reference}"),
            Self::Ssrn(reference) => write!(formatter, "ssrn:{reference}"),
            Self::Scholar(reference) => write!(formatter, "scholar:{reference}"),
            Self::Xiaohongshu(reference) => write!(formatter, "xiaohongshu:{reference}"),
            Self::X(reference) => write!(formatter, "x:{reference}"),
            Self::Hn(reference) => write!(formatter, "hn:{reference}"),
            Self::Youtube(reference) => write!(formatter, "youtube:{reference}"),
            Self::Polymarket(reference) => write!(formatter, "polymarket:{reference}"),
            Self::Reddit(reference) => write!(formatter, "reddit:{reference}"),
        }
    }
}

impl Serialize for PlatformRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "platform", rename_all = "snake_case")]
/// The typed search options of one platform.
pub enum PlatformSearchOptions {
    /// arXiv options.
    Arxiv(ArxivSearchOptions),
    /// SSRN options.
    Ssrn(SsrnSearchOptions),
    /// Google Scholar options.
    Scholar(ScholarSearchOptions),
    /// Xiaohongshu options.
    Xiaohongshu(XiaohongshuSearchOptions),
    /// X options.
    X(XSearchOptions),
    /// Hacker News options.
    Hn(HnSearchOptions),
    /// YouTube options.
    Youtube(YoutubeSearchOptions),
    /// Polymarket options.
    Polymarket(PolymarketSearchOptions),
    /// Reddit options.
    Reddit(RedditSearchOptions),
}

impl PlatformSearchOptions {
    /// Returns the default options of `platform`.
    #[must_use]
    pub fn defaults(platform: Platform) -> Self {
        match platform {
            Platform::Arxiv => Self::Arxiv(ArxivSearchOptions::default()),
            Platform::Ssrn => Self::Ssrn(SsrnSearchOptions::default()),
            Platform::Scholar => Self::Scholar(ScholarSearchOptions::default()),
            Platform::Xiaohongshu => Self::Xiaohongshu(XiaohongshuSearchOptions::default()),
            Platform::X => Self::X(XSearchOptions::default()),
            Platform::Hn => Self::Hn(HnSearchOptions::default()),
            Platform::Youtube => Self::Youtube(YoutubeSearchOptions::default()),
            Platform::Polymarket => Self::Polymarket(PolymarketSearchOptions::default()),
            Platform::Reddit => Self::Reddit(RedditSearchOptions::default()),
        }
    }

    /// Returns the platform these options belong to.
    #[must_use]
    pub const fn platform(&self) -> Platform {
        match self {
            Self::Arxiv(_) => Platform::Arxiv,
            Self::Ssrn(_) => Platform::Ssrn,
            Self::Scholar(_) => Platform::Scholar,
            Self::Xiaohongshu(_) => Platform::Xiaohongshu,
            Self::X(_) => Platform::X,
            Self::Hn(_) => Platform::Hn,
            Self::Youtube(_) => Platform::Youtube,
            Self::Polymarket(_) => Platform::Polymarket,
            Self::Reddit(_) => Platform::Reddit,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A platform search request; a page cursor encodes it completely.
pub(crate) struct PlatformSearchRequest {
    pub(crate) query: String,
    pub(crate) limit: u16,
    pub(crate) options: PlatformSearchOptions,
    /// The route-owned position of the requested page; absent for the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<String>,
}

impl PlatformSearchRequest {
    /// Checks the cross-field rules that argument parsing cannot express.
    pub(crate) fn validate(&self) -> Result<(), String> {
        match &self.options {
            PlatformSearchOptions::Arxiv(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Ssrn(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Scholar(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Xiaohongshu(_) => {
                XiaohongshuSearchOptions::validate(&self.query, self.limit)
            }
            PlatformSearchOptions::X(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Hn(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Youtube(options) => options.validate(&self.query, self.limit),
            PlatformSearchOptions::Polymarket(_) => {
                PolymarketSearchOptions::validate(&self.query, self.limit)
            }
            PlatformSearchOptions::Reddit(options) => options.validate(&self.query, self.limit),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
/// One platform entity in a result.
pub struct PlatformItem {
    #[serde(rename = "ref")]
    pub reference: PlatformRef,
    pub url: String,
    pub depth: ContentDepth,
    /// The item title; `null` for a platform whose entities have none, such as X posts.
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub published: Option<String>,
    #[serde(flatten)]
    pub data: PlatformItemData,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
/// The platform-owned fields of an item.
pub enum PlatformItemData {
    /// arXiv metadata.
    Arxiv(ArxivItemData),
    /// SSRN metadata.
    Ssrn(SsrnItemData),
    /// Google Scholar metadata.
    Scholar(ScholarItemData),
    /// Xiaohongshu note-card fields of a search result.
    Xiaohongshu(XiaohongshuItemData),
    /// Xiaohongshu fields of a fetched note.
    XiaohongshuNote(XiaohongshuNoteData),
    /// X fields of a post.
    X(XPostData),
    /// Hacker News fields of an item.
    Hn(HnItemData),
    /// YouTube fields of a video.
    Youtube(YoutubeItemData),
    /// Polymarket fields of an event or market.
    Polymarket(PolymarketItemData),
    /// Reddit fields of a post.
    Reddit(RedditItemData),
}

/// The most characters a list item keeps of a body-like text field; a fetch delivers the rest.
pub(crate) const LISTED_TEXT_CHARS: usize = 280;

/// Cuts a body-like `text` of a list item to [`LISTED_TEXT_CHARS`] characters, and returns its
/// full length in characters when it was longer.
pub(crate) fn cut_listed(text: &mut String) -> Option<usize> {
    let (end, _) = text.char_indices().nth(LISTED_TEXT_CHARS)?;
    let chars = LISTED_TEXT_CHARS + text[end..].chars().count();
    text.truncate(end);
    Some(chars)
}

impl PlatformItem {
    /// The item as a list carries it: its body-like text fields cut, discovery summaries whole.
    #[must_use]
    pub(crate) fn listed(mut self) -> Self {
        match &mut self.data {
            PlatformItemData::Hn(data) => data.cut_text(),
            PlatformItemData::Youtube(data) => data.cut_for_list(),
            PlatformItemData::Reddit(data) => data.cut_for_list(),
            PlatformItemData::X(data) => data.cut_for_list(),
            PlatformItemData::Arxiv(_)
            | PlatformItemData::Ssrn(_)
            | PlatformItemData::Scholar(_)
            | PlatformItemData::Xiaohongshu(_)
            | PlatformItemData::XiaohongshuNote(_)
            | PlatformItemData::Polymarket(_) => {}
        }
        self
    }
}

impl PlatformItem {
    /// The item as a fetch carries it beside a doc that holds its own text whole: that text cut
    /// as a list cuts it.
    #[must_use]
    pub(crate) fn cut_text_its_doc_holds(mut self) -> Self {
        match &mut self.data {
            PlatformItemData::Hn(data) => data.cut_text(),
            PlatformItemData::Reddit(data) => data.cut_text(),
            PlatformItemData::Arxiv(_)
            | PlatformItemData::Ssrn(_)
            | PlatformItemData::Scholar(_)
            | PlatformItemData::Xiaohongshu(_)
            | PlatformItemData::XiaohongshuNote(_)
            | PlatformItemData::X(_)
            | PlatformItemData::Youtube(_)
            | PlatformItemData::Polymarket(_) => {}
        }
        self
    }
}

/// The item fields a list reports once, beside its items, when every item has the same value.
pub(crate) const PAGE_LEVEL_FIELDS: [&str; 2] = ["depth", "item_type"];

/// The serialized `items` of a list, and the page-level fields every one of them shares, which
/// the items no longer carry.
pub(super) fn page_level<T: Serialize>(
    items: &[T],
) -> Result<(Map<String, Value>, Vec<Value>), serde_json::Error> {
    let mut items = items
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()?;
    let mut shared = Map::new();
    for field in PAGE_LEVEL_FIELDS {
        let Some(value) = items.first().and_then(|item| item.get(field)).cloned() else {
            continue;
        };
        if items.iter().all(|item| item.get(field) == Some(&value)) {
            for item in &mut items {
                if let Value::Object(item) = item {
                    item.remove(field);
                }
            }
            shared.insert(field.to_owned(), value);
        }
    }
    Ok((shared, items))
}

/// How a list continues past one page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum NextPage {
    /// The operation resumes from a cursor: the position of the next page, or `None` when no
    /// page follows.
    Position(Option<String>),
    /// The operation cannot resume: whether the upstream has results past this page, or `None`
    /// when it does not say.
    Unresumable(Option<bool>),
}

impl NextPage {
    #[cfg(test)]
    /// The position of the next page, when the operation resumes and one follows.
    pub(crate) fn into_position(self) -> Option<String> {
        match self {
            Self::Position(position) => position,
            Self::Unresumable(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
/// One page of platform search results, or of the items a collection lists.
pub struct PlatformSearchPage {
    pub platform: Platform,
    /// The route that produced the page.
    pub provider: &'static str,
    /// The collection the page lists, for an operation that lists one.
    pub collection: Option<PlatformCollection>,
    /// The items as a list carries them.
    pub items: Vec<PlatformItem>,
    /// How the page continues; its position is the cursor of the next page, which only the
    /// route that issued it may run.
    pub(crate) next: NextPage,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    pub attempts: Vec<ProviderAttempt>,
    pub diagnostic: Option<String>,
}

impl PlatformSearchPage {
    /// A page of `items`, each cut as a list carries it; `next` holds the next page's cursor.
    pub(crate) fn new(
        platform: Platform,
        provider: &'static str,
        collection: Option<PlatformCollection>,
        items: Vec<PlatformItem>,
        next: NextPage,
        attempts: Vec<ProviderAttempt>,
        diagnostic: Option<String>,
    ) -> Self {
        Self {
            platform,
            provider,
            collection,
            items: items.into_iter().map(PlatformItem::listed).collect(),
            next,
            attempts,
            diagnostic,
        }
    }
}

impl Serialize for PlatformSearchPage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Page<'a> {
            platform: Platform,
            provider: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            collection: Option<&'a PlatformCollection>,
            #[serde(flatten)]
            shared: Map<String, Value>,
            items: Vec<Value>,
            /// The cursor of the next page; absent when no page follows or the operation cannot
            /// resume.
            #[serde(skip_serializing_if = "Option::is_none")]
            next_cursor: Option<&'a str>,
            /// Whether results remain past the page, for an operation that cannot resume.
            #[serde(skip_serializing_if = "Option::is_none")]
            has_more: Option<bool>,
        }
        let (shared, items) = page_level(&self.items).map_err(S::Error::custom)?;
        let (next_cursor, has_more) = match &self.next {
            NextPage::Position(cursor) => (cursor.as_deref(), None),
            NextPage::Unresumable(has_more) => (None, *has_more),
        };
        Page {
            platform: self.platform,
            provider: self.provider,
            collection: self.collection.as_ref(),
            shared,
            items,
            next_cursor,
            has_more,
        }
        .serialize(serializer)
    }
}

#[derive(Clone, Debug, Serialize)]
/// A collection of platform entities, such as a playlist or a channel's uploads.
pub struct PlatformCollection {
    #[serde(rename = "ref")]
    pub reference: PlatformRef,
    pub url: String,
}

impl PlatformCollection {
    pub(crate) fn new(reference: PlatformRef) -> Self {
        Self {
            url: reference.canonical_url(),
            reference,
        }
    }
}

/// The attempt-target name of the comments operation.
pub(crate) const COMMENTS: &str = "comments";

#[derive(Clone, Debug)]
/// A request of the comments operation, one variant per platform that lists comments.
pub(crate) enum PlatformCommentsRequest {
    Xiaohongshu(XiaohongshuCommentsRequest),
    Youtube(YoutubeCommentsRequest),
}

impl PlatformCommentsRequest {
    pub(crate) fn platform(&self) -> Platform {
        match self {
            Self::Xiaohongshu(_) => Platform::Xiaohongshu,
            Self::Youtube(_) => Platform::Youtube,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
/// The comments of one platform entity, in the platform's own shape.
pub enum PlatformCommentsPage {
    Xiaohongshu(XiaohongshuCommentsPage),
    Youtube(YoutubeCommentsPage),
}

impl PlatformCommentsPage {
    /// Returns the provider attempts the page reports.
    #[must_use]
    pub fn attempts(&self) -> &[ProviderAttempt] {
        match self {
            Self::Xiaohongshu(page) => &page.attempts,
            Self::Youtube(page) => &page.attempts,
        }
    }

    /// Returns the diagnostic the page carries for `warnings`.
    #[must_use]
    pub fn into_diagnostic(self) -> Option<String> {
        match self {
            Self::Xiaohongshu(page) => page.diagnostic,
            Self::Youtube(page) => page.diagnostic,
        }
    }
}

/// The attempt-target name of the ask operation.
pub(crate) const ASK: &str = "ask";

#[derive(Clone, Debug)]
/// A request of the ask operation, one variant per platform that answers questions; each
/// platform defines what the answer may draw on.
pub(crate) enum PlatformAskRequest {
    X(XAskRequest),
    Youtube(YoutubeAskRequest),
}

impl PlatformAskRequest {
    pub(crate) fn platform(&self) -> Platform {
        match self {
            Self::X(_) => Platform::X,
            Self::Youtube(_) => Platform::Youtube,
        }
    }
}

#[derive(Clone, Debug)]
/// An answer of the ask operation, in the platform's own shape; the whole answer is relayed
/// content, and its output says so as `relayed`.
pub enum PlatformAskResult {
    X(XAskResult),
    Youtube(YoutubeAskResult),
}

impl Serialize for PlatformAskResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Relayed<'a, T> {
            relayed: bool,
            #[serde(flatten)]
            answer: &'a T,
        }
        match self {
            Self::X(answer) => Relayed {
                relayed: true,
                answer,
            }
            .serialize(serializer),
            Self::Youtube(answer) => Relayed {
                relayed: true,
                answer,
            }
            .serialize(serializer),
        }
    }
}

impl PlatformAskResult {
    /// Returns the provider attempts the answer reports.
    #[must_use]
    pub fn attempts(&self) -> &[ProviderAttempt] {
        match self {
            Self::X(answer) => &answer.attempts,
            Self::Youtube(answer) => &answer.attempts,
        }
    }

    /// Returns the diagnostic the answer carries for `warnings`.
    #[must_use]
    pub fn into_diagnostic(self) -> Option<String> {
        match self {
            Self::X(answer) => answer.diagnostic,
            Self::Youtube(answer) => answer.diagnostic,
        }
    }
}

/// One route's search result before cursor encoding.
pub(crate) struct PlatformSearchOutcome {
    pub(crate) items: Vec<PlatformItem>,
    /// How the results continue; a position is route-owned.
    pub(crate) next_page: NextPage,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

#[derive(Clone, Debug)]
/// A platform fetch request.
pub(crate) struct PlatformFetchRequest {
    pub(crate) reference: PlatformRef,
    pub(crate) depth: ContentDepth,
    /// The access token that opens the entity, for a platform that needs one; it never reaches
    /// the ref, the canonical URL, or the journal.
    pub(crate) access: Option<AccessToken>,
    pub(crate) options: PlatformFetchOptions,
}

impl PlatformFetchRequest {
    /// Builds a request with the platform's default fetch options.
    pub(crate) fn new(reference: PlatformRef, depth: ContentDepth) -> Self {
        Self {
            options: PlatformFetchOptions::defaults(reference.platform()),
            reference,
            depth,
            access: None,
        }
    }

    /// Checks the cross-field rules that argument parsing cannot express.
    pub(crate) fn validate(&self) -> Result<(), String> {
        match &self.options {
            PlatformFetchOptions::Youtube(options) => options.validate(self.depth),
            PlatformFetchOptions::Arxiv
            | PlatformFetchOptions::Ssrn
            | PlatformFetchOptions::Scholar
            | PlatformFetchOptions::Xiaohongshu
            | PlatformFetchOptions::X
            | PlatformFetchOptions::Hn
            | PlatformFetchOptions::Polymarket
            | PlatformFetchOptions::Reddit => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// The typed fetch options of one platform; a platform without fetch options has an empty
/// variant.
pub(crate) enum PlatformFetchOptions {
    Arxiv,
    Ssrn,
    Scholar,
    Xiaohongshu,
    X,
    Hn,
    Youtube(YoutubeFetchOptions),
    Polymarket,
    Reddit,
}

impl PlatformFetchOptions {
    /// Returns the default fetch options of `platform`.
    pub(crate) fn defaults(platform: Platform) -> Self {
        match platform {
            Platform::Arxiv => Self::Arxiv,
            Platform::Ssrn => Self::Ssrn,
            Platform::Scholar => Self::Scholar,
            Platform::Xiaohongshu => Self::Xiaohongshu,
            Platform::X => Self::X,
            Platform::Hn => Self::Hn,
            Platform::Youtube => Self::Youtube(YoutubeFetchOptions::default()),
            Platform::Polymarket => Self::Polymarket,
            Platform::Reddit => Self::Reddit,
        }
    }
}

/// One route's fetch result before the full-text stage.
pub(crate) struct PlatformFetchOutcome {
    /// The metadata item; its ref carries the version the platform returned.
    pub(crate) item: PlatformItem,
    /// The full-text source; `Urls` is empty unless the request asks for the full text. At
    /// thread depth, a `Native` body is the discussion document, delivered like a full text.
    pub(crate) content_source: FullTextSource,
    pub(crate) attempts: Vec<ProviderAttempt>,
    pub(crate) diagnostic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// Where the full text of an item lives: URLs to read in order, or the body the route itself
/// read and verified in the same attempt.
pub(crate) enum FullTextSource {
    /// URLs to read in order; empty unless the request asks for the full text.
    Urls(Vec<String>),
    /// The platform-native body; it needs no Web Fetch provider.
    Native(Body),
}

#[derive(Clone, Debug, Serialize)]
/// What a transcript document holds: one timed text of a video, by language and origin.
pub struct TranscriptInfo {
    pub language: String,
    pub source: TranscriptSource,
    /// The timed cues the document renders.
    pub cues: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// Who made the timed text of a transcript.
pub enum TranscriptSource {
    /// Captions the publisher uploaded.
    Manual,
    /// The platform's automatic speech recognition.
    Asr,
    /// A model that watched and listened to the video; not verbatim.
    Model,
}

#[derive(Clone, Debug, Serialize)]
/// One fetched platform item: its metadata and, at full-text depth, a reference to its body.
pub struct PlatformFetchResult {
    pub platform: Platform,
    /// The route that returned the metadata.
    pub provider: &'static str,
    #[serde(flatten)]
    pub item: PlatformItem,
    #[serde(flatten)]
    pub content: Option<PlatformContent>,
    /// Every attempt of the command; the binary lists them only under `--verbose`.
    #[serde(skip)]
    pub attempts: Vec<ProviderAttempt>,
    #[serde(skip)]
    pub diagnostic: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
/// The full text of a platform item; the body itself never serializes, only the document it
/// was delivered as.
pub struct PlatformContent {
    /// The URL the body was read from, when it is not the item's URL.
    #[serde(rename = "content_url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The provider that produced the body, when it is not the route that read the item: the
    /// Web Fetch provider that read its URL.
    #[serde(rename = "content_provider", skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    #[serde(skip)]
    pub body: Body,
    /// The file the body was delivered as, once written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<DeliveredDoc>,
}

impl PlatformContent {
    /// Wraps a body the route read itself, from the item's own URL.
    #[must_use]
    pub fn native(body: Body) -> Self {
        Self {
            url: None,
            provider: None,
            body,
            doc: None,
        }
    }

    /// Wraps a body the Web Fetch provider `provider` read from `url`, for the item at
    /// `item_url`; a URL that repeats the item's is left out.
    #[must_use]
    pub fn read(item_url: &str, url: String, provider: &'static str, body: Body) -> Self {
        Self {
            url: (url != item_url).then_some(url),
            provider: Some(provider),
            body,
            doc: None,
        }
    }
}

#[cfg(test)]
/// Whether `item`'s `field` is a cut of `full`, a non-empty prefix shorter than it, and the
/// full length reported beside it in `<field>_chars`.
pub(crate) fn cut_of(item: &Value, field: &str, full: &str) -> (bool, Value) {
    let cut = item[field].as_str().unwrap_or_default();
    (
        !cut.is_empty() && cut.len() < full.len() && full.starts_with(cut),
        item[format!("{field}_chars")].clone(),
    )
}

#[cfg(test)]
/// The JSON of the `reference` item with `data` as a one-item list page carries it, with the
/// page's fields beside it.
pub(crate) fn listed_json(platform: Platform, reference: &str, data: PlatformItemData) -> Value {
    let reference = PlatformRef::parse(platform, reference).expect("a valid ref");
    let item = PlatformItem {
        url: reference.canonical_url(),
        reference,
        depth: ContentDepth::Snippet,
        title: None,
        authors: Vec::new(),
        published: None,
        data,
    };
    let page = PlatformSearchPage::new(
        platform,
        "route",
        None,
        vec![item],
        NextPage::Position(None),
        Vec::new(),
        None,
    );
    let mut page = serde_json::to_value(page).expect("a page serializes");
    let mut item = page["items"][0].take();
    for field in PAGE_LEVEL_FIELDS {
        if let Some(value) = page.get(field) {
            item[field] = value.clone();
        }
    }
    item
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{ContentDepth, NextPage, Platform, PlatformItem, PlatformItemData, PlatformRef};
    use super::{PlatformAskResult, PlatformCommentsPage, PlatformSearchPage, cut_listed};
    use crate::types::{
        AskedVideo, HnItemData, HnItemType, XAskResult, XiaohongshuCommentsPage, YoutubeAskResult,
        YoutubeCommentsPage,
    };

    fn hn_item(id: &str, depth: ContentDepth, item_type: HnItemType) -> PlatformItem {
        let reference = PlatformRef::parse(Platform::Hn, id).expect("an hn ref");
        PlatformItem {
            url: reference.canonical_url(),
            reference,
            depth,
            title: None,
            authors: Vec::new(),
            published: None,
            data: PlatformItemData::Hn(HnItemData {
                item_type,
                link_url: None,
                points: None,
                comments: None,
                text: None,
                text_chars: None,
                story_ref: None,
                story_title: None,
                parent_ref: None,
                comments_delivered: None,
                order: None,
            }),
        }
    }

    fn page(items: Vec<PlatformItem>, next: NextPage) -> Value {
        serde_json::to_value(PlatformSearchPage::new(
            Platform::Hn,
            "hn_api",
            None,
            items,
            next,
            Vec::new(),
            None,
        ))
        .expect("a page serializes")
    }

    /// The page's own depth and item type, and each item's.
    fn levels(page: &Value) -> (Value, Vec<Value>) {
        let level = |value: &Value| json!([value.get("depth"), value.get("item_type")]);
        let items = page["items"].as_array().expect("items");
        (level(page), items.iter().map(level).collect())
    }

    #[test]
    fn a_page_reports_once_the_depth_and_item_type_every_item_shares() {
        let shared = page(
            vec![
                hn_item("hn:1", ContentDepth::Snippet, HnItemType::Story),
                hn_item("hn:2", ContentDepth::Snippet, HnItemType::Story),
            ],
            NextPage::Position(None),
        );
        let mixed = page(
            vec![
                hn_item("hn:1", ContentDepth::Snippet, HnItemType::Story),
                hn_item("hn:2", ContentDepth::Snippet, HnItemType::Comment),
            ],
            NextPage::Position(None),
        );

        assert_eq!(
            [levels(&shared), levels(&mixed)],
            [
                (
                    json!(["snippet", "story"]),
                    vec![json!([null, null]), json!([null, null])]
                ),
                (
                    json!(["snippet", null]),
                    vec![json!([null, "story"]), json!([null, "comment"])]
                ),
            ]
        );
    }

    #[test]
    fn an_empty_page_keeps_its_items_and_reports_no_shared_field() {
        assert_eq!(
            page(Vec::new(), NextPage::Position(None)),
            json!({"platform": "hn", "provider": "hn_api", "items": []})
        );
    }

    #[test]
    fn a_resumable_page_names_its_cursor_and_an_unresumable_one_whether_more_remain() {
        let continuations = [
            NextPage::Position(Some("v1.hn_api.e30".into())),
            NextPage::Position(None),
            NextPage::Unresumable(Some(false)),
            NextPage::Unresumable(None),
        ]
        .map(|next| {
            let page = page(Vec::new(), next);
            (
                page.get("next_cursor").cloned(),
                page.get("has_more").cloned(),
            )
        });

        assert_eq!(
            continuations,
            [
                (Some(json!("v1.hn_api.e30")), None),
                (None, None),
                (None, Some(json!(false))),
                (None, None),
            ]
        );
    }

    #[test]
    fn every_ask_answer_is_marked_as_relayed_content() {
        let video = PlatformRef::parse(Platform::Youtube, "youtube:jNQXAC9IVRw").expect("a ref");
        let answers = [
            PlatformAskResult::X(XAskResult {
                platform: Platform::X,
                provider: "xai",
                query: "What do people say?".into(),
                answer: "They like it.".into(),
                sources: Vec::new(),
                attempts: Vec::new(),
                diagnostic: None,
            }),
            PlatformAskResult::Youtube(YoutubeAskResult {
                platform: Platform::Youtube,
                provider: "gemini_api",
                video: AskedVideo {
                    url: video.canonical_url(),
                    reference: video,
                    title: None,
                },
                question: "What animal is shown?".into(),
                answer: "Elephants.".into(),
                model: None,
                usage: None,
                attempts: Vec::new(),
                diagnostic: None,
            }),
        ]
        .map(|answer| serde_json::to_value(answer).expect("an answer serializes"));

        assert_eq!(
            answers.map(|answer| (answer["relayed"].clone(), answer["answer"].clone())),
            [
                (json!(true), json!("They like it.")),
                (json!(true), json!("Elephants.")),
            ]
        );
    }

    #[test]
    fn comments_name_their_item_as_the_subject_on_every_platform() {
        let note = PlatformRef::parse(
            Platform::Xiaohongshu,
            "xiaohongshu:66f0a1b2c3d4e5f607100001",
        )
        .expect("a note ref");
        let video = PlatformRef::parse(Platform::Youtube, "youtube:jNQXAC9IVRw").expect("a ref");
        let pages = [
            PlatformCommentsPage::Xiaohongshu(XiaohongshuCommentsPage {
                platform: Platform::Xiaohongshu,
                provider: "xiaohongshu_browser",
                subject: note,
                comments: Vec::new(),
                has_more: false,
                attempts: Vec::new(),
                diagnostic: None,
            }),
            PlatformCommentsPage::Youtube(YoutubeCommentsPage {
                platform: Platform::Youtube,
                provider: "youtube_api",
                subject: video,
                comments: Vec::new(),
                has_more: false,
                attempts: Vec::new(),
                diagnostic: None,
            }),
        ]
        .map(|page| serde_json::to_value(page).expect("a page serializes"));

        assert_eq!(
            pages,
            [
                json!({
                    "platform": "xiaohongshu",
                    "provider": "xiaohongshu_browser",
                    "subject_ref": "xiaohongshu:66f0a1b2c3d4e5f607100001",
                    "comments": [],
                    "has_more": false,
                }),
                json!({
                    "platform": "youtube",
                    "provider": "youtube_api",
                    "subject_ref": "youtube:jNQXAC9IVRw",
                    "comments": [],
                    "has_more": false,
                }),
            ]
        );
    }

    #[test]
    fn a_listed_text_keeps_its_first_280_characters_and_reports_its_full_length() {
        let mut long = "字".repeat(281);
        let mut short = "a".repeat(280);

        let lengths = (cut_listed(&mut long), cut_listed(&mut short));

        assert_eq!(
            (lengths, long.chars().count(), short.len()),
            ((Some(281), None), 280, 280)
        );
    }
}
