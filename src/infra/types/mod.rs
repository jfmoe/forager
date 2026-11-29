//! Zero-IO shared shapes: capabilities, platforms, errors, attempts, and outcomes.

mod attempt;
mod body;
mod capability;
mod deadline;
mod document;
mod error;
mod failure;
mod live_check_rule;
mod outcome;
mod platform;
mod platform_arxiv;
mod platform_hn;
mod platform_polymarket;
mod platform_polymarket_history;
mod platform_polymarket_price;
mod platform_reddit;
mod platform_scholar;
mod platform_ssrn;
mod platform_ssrn_search;
mod platform_x;
mod platform_xiaohongshu;
mod platform_xiaohongshu_comments;
mod platform_youtube;
mod platform_youtube_comments;
mod platform_youtube_model;
mod platform_youtube_videos;
mod search;
mod web_url;

pub use attempt::{AttemptDisposition, AttemptTarget, ProviderAttempt};
pub(crate) use body::push_joined;
pub use body::{Body, Thread, ThreadComment, Transcript, TranscriptChapter, TranscriptCue};
pub use capability::{Capability, CapabilitySet, FallbackPolicy};
pub(crate) use deadline::{Deadline, MIN_USEFUL_SLICE_SECONDS};
pub use document::{DeliveredDoc, OutlineEntry};
pub use error::{AttemptErrorKind, ErrorFamily, ErrorKind, ProviderError};
pub use failure::{Cause, ErrorReport, OptInRefusal};
pub use live_check_rule::LiveCheckRule;
pub(crate) use outcome::{DENSITY_MAX_CHARS, DENSITY_MAX_UNIQUE_LINES, MIN_FETCH_CONTENT_CHARS};
pub use outcome::{ExaOutcome, FetchOutcome, FetchResult, JournalOutcome, MapOutcome};
#[cfg(test)]
pub(crate) use platform::cut_of;
pub(crate) use platform::{
    ASK, COMMENTS, FullTextSource, NextPage, PAGE_LEVEL_FIELDS, PlatformAskRequest,
    PlatformCommentsRequest, PlatformFetchOptions, PlatformFetchOutcome, PlatformFetchRequest,
    PlatformSearchOutcome, PlatformSearchRequest,
};
pub use platform::{
    ContentDepth, Platform, PlatformAskResult, PlatformCollection, PlatformCommentsPage,
    PlatformContent, PlatformFetchResult, PlatformItem, PlatformItemData, PlatformRef,
    PlatformSearchOptions, PlatformSearchPage, TranscriptInfo, TranscriptSource,
};
pub use platform_arxiv::{ArxivItemData, ArxivRef, ArxivSearchOptions, ArxivSort};
pub use platform_hn::{
    HnItemData, HnItemType, HnRankedItem, HnRef, HnSearchOptions, HnSearchType, HnSort,
    HnStoriesList, HnStoriesResult, HnThreadOrder,
};
pub(crate) use platform_hn::{HnStoriesOutcome, HnStoriesRequest, STORIES};
pub(crate) use platform_polymarket::{
    BookTop, Price, QuoteSource, event_status, market_status, price_market,
};
pub use platform_polymarket::{
    PolymarketBasis, PolymarketEventFields, PolymarketEventLink, PolymarketItemData,
    PolymarketKind, PolymarketMarket, PolymarketMarketFields, PolymarketPriceSource, PolymarketRef,
    PolymarketSearchOptions, PolymarketStatus, PolymarketTopMarket,
};
pub(crate) use platform_polymarket_history::{
    HISTORY, PolymarketHistoryOutcome, PolymarketHistoryRequest,
};
pub use platform_polymarket_history::{
    PolymarketBucket, PolymarketHistoryMarket, PolymarketHistoryResult, PolymarketInterval,
    PolymarketPricePoint, PolymarketWindow,
};
pub use platform_reddit::{
    RedditItemData, RedditRef, RedditSearchOptions, RedditSnippetSource, RedditSort,
    RedditThreadOrder, RedditTime,
};
pub(crate) use platform_scholar::{
    CITED_BY, SCHOLAR_MAX_LIMIT, ScholarCitedByRequest, ScholarCitedBySort,
};
pub use platform_scholar::{
    ScholarCluster, ScholarItemData, ScholarRef, ScholarResource, ScholarResult,
    ScholarSearchOptions, ScholarVersion,
};
pub use platform_ssrn::{SsrnItemData, SsrnRef};
pub use platform_ssrn_search::{
    SsrnDateRange, SsrnSearchOptions, SsrnSearchScope, SsrnSort, SsrnSortOrder, SsrnWorkType,
};
pub(crate) use platform_x::{XAskOutcome, XAskRequest};
pub use platform_x::{
    XAskResult, XPostData, XPostRole, XRef, XSearchOptions, XSource, XThreadPost,
};
pub(crate) use platform_xiaohongshu::AccessToken;
pub use platform_xiaohongshu::{
    XiaohongshuImage, XiaohongshuItemData, XiaohongshuNoteData, XiaohongshuNoteType,
    XiaohongshuPublishTime, XiaohongshuRef, XiaohongshuSearchOptions, XiaohongshuSort,
    XiaohongshuVideo,
};
pub use platform_xiaohongshu_comments::{
    XiaohongshuComment, XiaohongshuCommentsPage, XiaohongshuReply,
};
pub(crate) use platform_xiaohongshu_comments::{
    XiaohongshuCommentsOutcome, XiaohongshuCommentsRequest,
};
pub use platform_youtube::{
    YoutubeCaptionSource, YoutubeCaptionTrack, YoutubeChapter, YoutubeDuration, YoutubeItemData,
    YoutubeKind, YoutubeLiveStatus, YoutubeRef, YoutubeSearchOptions, YoutubeSort,
};
pub(crate) use platform_youtube::{
    YoutubeCollection, YoutubeFetchOptions, chapters_from_description, transcript_chapters,
};
pub use platform_youtube_comments::{YoutubeComment, YoutubeCommentsPage, YoutubeReply};
pub(crate) use platform_youtube_comments::{
    YoutubeCommentSort, YoutubeCommentsOutcome, YoutubeCommentsRequest,
};
pub use platform_youtube_model::{
    AskedVideo, ModelUsage, PlatformTranscribeResult, YoutubeAskResult,
};
pub(crate) use platform_youtube_model::{
    ModelAnswerOutcome, ModelTranscriptOutcome, TRANSCRIBE, YoutubeAskRequest,
    YoutubeTranscribeRequest,
};
pub(crate) use platform_youtube_videos::{VIDEOS, YoutubeVideosOutcome, YoutubeVideosRequest};
pub use search::{CapabilityGap, SearchCandidate, SearchOutcome, Source};
pub(crate) use search::{DocumentationSearchOutcome, SupplementalSearchOutcome};
pub(crate) use web_url::web_url_problem;
