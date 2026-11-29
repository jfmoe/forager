//! Xiaohongshu comments: reading the comment responses of one note page with native input,
//! then judging them: their order and ownership checks, and the comments and replies they
//! decode into.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;

use super::page::{Reading, Tracked, input_failure, page_script, site_capture};
use super::{
    PageFacts, XiaohongshuBrowser, beijing_time, classify_blocks, count_text, describe,
    is_note_page, note_unavailable, runtime, unfinished_read, without_token,
};
use crate::net::AttemptFailure;
use crate::providers::browser::{
    CaptureLevel, Exchange, InputFailure, Page, RequestMethod, ResponseBody,
};
use crate::providers::execution::execute_anonymous;
use crate::types::{
    COMMENTS, ProviderError, XiaohongshuComment, XiaohongshuCommentsOutcome,
    XiaohongshuCommentsRequest, XiaohongshuRef, XiaohongshuReply,
};

/// Top-level comments in one `comment/page` response.
const PAGE_SIZE: u16 = 10;
const TOP_LEVEL: Tracked = Tracked {
    path: "/api/sns/web/v2/comment/page",
    method: RequestMethod::Get,
};
const REPLIES: Tracked = Tracked {
    path: "/api/sns/web/v2/comment/sub/page",
    method: RequestMethod::Get,
};
// How long an expand click has to show its effect: its button gone or a reply page loaded.
const CLICK_CHECK: Duration = Duration::from_secs(5);

impl XiaohongshuBrowser {
    /// Reads the top-level comments `limit` needs and expands the first `replies` delivered
    /// comments that have more replies, in one browser command on the note page.
    pub(crate) async fn comments(
        &self,
        request: &XiaohongshuCommentsRequest,
    ) -> Result<XiaohongshuCommentsOutcome, ProviderError> {
        let token = &request.access;
        let execution = execute_anonymous(self.settings(COMMENTS), move |deadline| async move {
            let read = async {
                let data = self
                    .browser
                    .read(capture, deadline, async |page| {
                        observe_comments(page, request).await
                    })
                    .await?;
                read_comments(&data, request)
            };
            read.await
                .map(|value| (None, value))
                .map_err(|failure| without_token(failure, token))
        })
        .await?;
        let (comments, has_more) = execution.value;
        Ok(XiaohongshuCommentsOutcome {
            comments,
            has_more,
            attempts: execution.attempts,
            diagnostic: execution.diagnostic,
        })
    }
}

fn capture(url: &Url) -> CaptureLevel {
    site_capture(url, &[TOP_LEVEL.path, REPLIES.path])
}

/// Drives one comments read: opens the note page with its access token, scrolls its comment
/// panel for the top-level pages `limit` needs, and expands the replies of the selected
/// comments on each page before scrolling on. Returns what the page showed and answered.
async fn observe_comments(
    page: &mut Page,
    request: &XiaohongshuCommentsRequest,
) -> Result<CommentsData, AttemptFailure> {
    let mut reading = Reading::new(page);
    let expand_failure = drive_comments(&mut reading, request).await?;
    let observed = reading.finish()?;
    Ok(CommentsData {
        responses: captured_comments(&observed.exchanges),
        page: observed.page,
        timed_out: observed.timed_out,
        body_missing: observed.body_missing,
        expand_failure,
    })
}

/// Returns why a selected comment's replies could not be expanded.
async fn drive_comments(
    reading: &mut Reading<'_>,
    request: &XiaohongshuCommentsRequest,
) -> Result<Option<String>, AttemptFailure> {
    reading
        .navigate(&request.note.access_url(&request.access))
        .await?;
    if !reading.next(TOP_LEVEL, 0, false).await? {
        return Ok(None);
    }
    let needed = usize::from(request.limit.div_ceil(PAGE_SIZE));
    let mut expanded = 0;
    loop {
        // Each page's targets are expanded where the page shows them, before the next scroll.
        // Wheeling a target into view can make the page load its next page by itself, so the
        // targets are counted again until none is left.
        loop {
            let due = expansion_targets(&captured_comments(reading.exchanges()), request);
            if due.len() <= expanded {
                break;
            }
            for id in due.into_iter().skip(expanded) {
                let sent = reading.page().requests_sent();
                if let Some(reason) = expand_replies(reading, &id, sent).await? {
                    return Ok(Some(format!("{reason} for comment {id}")));
                }
                if !reading.answer(REPLIES, sent).await? {
                    return Ok(None);
                }
                expanded += 1;
            }
        }
        let responses = captured_comments(reading.exchanges());
        let pages = responses
            .iter()
            .filter(|response| response.kind == ResponseKind::Page)
            .collect::<Vec<_>>();
        let more = pages
            .last()
            .and_then(|response| response.body.data.as_ref())
            .is_some_and(|page| page.has_more);
        if pages.len() >= needed || !more {
            return Ok(None);
        }
        if !reading.more(TOP_LEVEL).await? {
            return Ok(None);
        }
    }
}

/// The IDs of the first `replies` delivered comments that have more replies than they carry,
/// among the first `limit` comments of `responses`. Delivery order runs across pages, so the
/// targets of the pages read so far are always the first of the targets of the whole read.
fn expansion_targets(
    responses: &[CapturedComments],
    request: &XiaohongshuCommentsRequest,
) -> Vec<String> {
    let mut seen = HashSet::new();
    responses
        .iter()
        .filter(|response| response.kind == ResponseKind::Page)
        .filter_map(|response| response.body.data.as_ref())
        .flat_map(|page| &page.comments)
        .filter(|comment| seen.insert(comment.id.as_str()))
        .take(usize::from(request.limit))
        .filter(|comment| comment.sub_comment_has_more)
        .take(usize::from(request.replies))
        .map(|comment| comment.id.clone())
        .collect()
}

/// Clicks "展开 N 条回复" under one top-level comment with the pointer, then confirms the click
/// took effect: the button gone, or a reply page requested once `sent` requests had gone out.
/// Returns why it could not.
async fn expand_replies(
    reading: &mut Reading<'_>,
    id: &str,
    sent: u64,
) -> Result<Option<String>, AttemptFailure> {
    let element = serde_json::Value::from(format!("comment-{id}"));
    let missing = page_script(&format!(
        "const item = document.getElementById({element}); if (!item) return 'no_comment_element'; return item.closest('.parent-comment') ? null : 'no_parent_comment';"
    ));
    if let Some(reason) = reading.page().evaluate::<Option<String>>(&missing).await? {
        return Ok(Some(if reason == "no_comment_element" {
            reason
        } else {
            "no_parent_comment".into()
        }));
    }
    let buttons = format!(
        r"(() => {{
    const item = document.getElementById({element});
    const parent = item && item.closest('.parent-comment');
    if (!parent) return [];
    return [...parent.querySelectorAll('.reply-container .show-more')]
      .filter((element) => /展开\s*\d+\s*条回复/.test(element.textContent || ''));
  }})()"
    );
    let clicked = reading.page().click(&buttons).await;
    if let Some(missed) = input_failure(clicked)? {
        return Ok(Some(missed.describe(match missed.failure {
            InputFailure::NoTarget => "no_expand_button",
            InputFailure::AmbiguousTarget => "ambiguous_expand_button",
            other => other.reason(),
        })));
    }
    let gone = format!(r#"{buttons}.every((element) => element.closest('[aria-hidden="true"]'))"#);
    if reading.confirm(REPLIES, sent, &gone, CLICK_CHECK).await? {
        Ok(None)
    } else {
        Ok(Some("click_missed".into()))
    }
}

/// The comment and reply responses the read kept, with the request parameters that say which
/// note, page, and comment they answer.
fn captured_comments(exchanges: &[Exchange]) -> Vec<CapturedComments> {
    exchanges
        .iter()
        .filter_map(|exchange| {
            let kind = if TOP_LEVEL.matches(exchange) {
                ResponseKind::Page
            } else if REPLIES.matches(exchange) {
                ResponseKind::Sub
            } else {
                return None;
            };
            let ResponseBody::Received(body) = &exchange.body else {
                return None;
            };
            let mut params = CommentParams::default();
            for (name, value) in exchange.url.query_pairs() {
                match name.as_ref() {
                    "note_id" => params.note_id = value.into_owned(),
                    "cursor" => params.cursor = value.into_owned(),
                    "root_comment_id" => params.root_comment_id = Some(value.into_owned()),
                    _ => {}
                }
            }
            let body = serde_json::from_str(body).unwrap_or_else(|_| CommentsBody {
                msg: Some("not a comments body".into()),
                data: None,
            });
            Some(CapturedComments { kind, params, body })
        })
        .collect()
}

/// What one comments command observed.
#[derive(Debug, Default)]
#[cfg_attr(test, derive(Deserialize))]
#[cfg_attr(test, serde(default))]
struct CommentsData {
    page: PageFacts,
    /// The read deadline passed before the expected responses arrived.
    timed_out: bool,
    /// An awaited comment response finished loading, but the browser returned no body for it.
    body_missing: bool,
    /// Why the page logic could not expand the replies of a selected comment.
    expand_failure: Option<String>,
    /// Every captured `comment/page` and `comment/sub/page` exchange with a body, in the order
    /// the responses ended.
    responses: Vec<CapturedComments>,
}

#[derive(Debug, Deserialize)]
struct CapturedComments {
    kind: ResponseKind,
    params: CommentParams,
    body: CommentsBody,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ResponseKind {
    /// `comment/page`: top-level comments.
    Page,
    /// `comment/sub/page`: the replies of one top-level comment.
    Sub,
}

/// The query parameters of the request that the response answers.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CommentParams {
    note_id: String,
    cursor: String,
    root_comment_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CommentsBody {
    #[serde(default)]
    msg: Option<String>,
    #[serde(default)]
    data: Option<CommentsPage>,
}

#[derive(Debug, Deserialize)]
struct CommentsPage {
    #[serde(default)]
    comments: Vec<RawComment>,
    #[serde(default)]
    cursor: String,
    has_more: bool,
}

/// A top-level comment or a reply, as Xiaohongshu answers it.
#[derive(Debug, Deserialize)]
struct RawComment {
    id: String,
    #[serde(default)]
    content: Option<String>,
    /// Milliseconds since the Unix epoch.
    #[serde(default)]
    create_time: Option<i64>,
    #[serde(default)]
    ip_location: Option<String>,
    #[serde(default)]
    like_count: Option<serde_json::Value>,
    #[serde(default)]
    sub_comment_count: Option<serde_json::Value>,
    /// Where the first reply page after the carried replies starts.
    #[serde(default)]
    sub_comment_cursor: Option<String>,
    #[serde(default)]
    sub_comment_has_more: bool,
    /// The replies a top-level comment carries, usually one.
    #[serde(default)]
    sub_comments: Vec<RawComment>,
    #[serde(default)]
    user_info: RawUser,
    /// The comment or reply a reply answers.
    #[serde(default)]
    target_comment: Option<RawTarget>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawUser {
    user_id: Option<String>,
    nickname: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTarget {
    id: String,
}

/// Classifies the page facts, checks that the comment responses answer the request, and
/// decodes the delivered comments with whether more top-level comments remain.
fn read_comments(
    data: &CommentsData,
    request: &XiaohongshuCommentsRequest,
) -> Result<(Vec<XiaohongshuComment>, bool), AttemptFailure> {
    let requested = &request.note;
    classify_blocks(&data.page, |code, notice| {
        note_unavailable(requested, code, notice)
    })?;
    if data.body_missing {
        return Err(runtime(format!(
            "a Xiaohongshu comment response arrived without its body on {}",
            describe(&data.page)
        )));
    }
    if let Some(failure) = &data.expand_failure {
        return Err(runtime(format!(
            "the Xiaohongshu page logic could not expand the replies of a comment ({failure})"
        )));
    }
    let needed = usize::from(request.limit.div_ceil(PAGE_SIZE));
    let pages = top_level_pages(data, requested, needed)?;
    let mut seen = HashSet::new();
    let mut comments = pages
        .iter()
        .flat_map(|page| &page.comments)
        .filter(|comment| seen.insert(comment.id.as_str()))
        .collect::<Vec<_>>();
    let upstream_has_more = pages.last().is_some_and(|page| page.has_more);
    if comments.is_empty() {
        if pages[0].has_more {
            return Err(runtime(
                "Xiaohongshu listed no comments on the first page but says more remain".into(),
            ));
        }
        return Ok((Vec::new(), false));
    }
    let limit = usize::from(request.limit);
    let has_more = upstream_has_more || comments.len() > limit;
    comments.truncate(limit);
    let expanded = reply_pages(data, requested, &comments, usize::from(request.replies))?;
    let decoded = comments
        .into_iter()
        .map(|comment| decode_comment(comment, expanded.get(comment.id.as_str()).copied()))
        .collect();
    Ok((decoded, has_more))
}

/// Returns the top-level comment pages that answer the request: each for the requested note,
/// each continuing from the cursor the previous one returned, up to `needed` pages or the
/// last one.
fn top_level_pages<'a>(
    data: &'a CommentsData,
    requested: &XiaohongshuRef,
    needed: usize,
) -> Result<Vec<&'a CommentsPage>, AttemptFailure> {
    let answering = data
        .responses
        .iter()
        .filter(|response| response.kind == ResponseKind::Page)
        .collect::<Vec<_>>();
    let mut pages = Vec::new();
    let mut cursor = "";
    for (index, response) in answering.iter().take(needed).enumerate() {
        check_note(&response.params, requested)?;
        if response.params.cursor != cursor {
            return Err(runtime(format!(
                "Xiaohongshu comment page {} continued from cursor `{}`, not `{cursor}`",
                index + 1,
                response.params.cursor
            )));
        }
        let Some(page) = &response.body.data else {
            return Err(runtime(format!(
                "Xiaohongshu comment page {} has no comments data ({})",
                index + 1,
                response.body.msg.as_deref().unwrap_or("no message")
            )));
        };
        pages.push(page);
        if !page.has_more {
            return Ok(pages);
        }
        cursor = &page.cursor;
    }
    if pages.len() < needed {
        return Err(incomplete(
            data,
            requested,
            &format!("{} of {needed} comment pages", pages.len()),
        ));
    }
    Ok(pages)
}

/// Returns the first reply page of each comment the command expands: the first `replies`
/// delivered comments with more replies than they carry. Each reply page must belong to the
/// requested note and one of those comments, and start where the comment's carried replies
/// end.
fn reply_pages<'a>(
    data: &'a CommentsData,
    requested: &XiaohongshuRef,
    delivered: &[&'a RawComment],
    replies: usize,
) -> Result<HashMap<&'a str, &'a CommentsPage>, AttemptFailure> {
    let selected = delivered
        .iter()
        .filter(|comment| comment.sub_comment_has_more)
        .take(replies)
        .map(|comment| (comment.id.as_str(), *comment))
        .collect::<HashMap<_, _>>();
    let mut expanded = HashMap::new();
    for response in data
        .responses
        .iter()
        .filter(|response| response.kind == ResponseKind::Sub)
    {
        check_note(&response.params, requested)?;
        let root = response.params.root_comment_id.as_deref().unwrap_or("");
        let Some(comment) = selected.get(root) else {
            return Err(runtime(format!(
                "Xiaohongshu answered replies of comment `{root}`, which this command did not expand"
            )));
        };
        let start = comment.sub_comment_cursor.as_deref().unwrap_or("");
        if response.params.cursor != start {
            return Err(runtime(format!(
                "the first Xiaohongshu reply page of comment `{root}` started from cursor `{}`, not `{start}`",
                response.params.cursor
            )));
        }
        let Some(page) = &response.body.data else {
            return Err(runtime(format!(
                "the Xiaohongshu reply page of comment `{root}` has no replies data ({})",
                response.body.msg.as_deref().unwrap_or("no message")
            )));
        };
        if expanded.insert(comment.id.as_str(), page).is_some() {
            return Err(runtime(format!(
                "Xiaohongshu answered more than one reply page of comment `{root}`"
            )));
        }
    }
    if expanded.len() < selected.len() {
        return Err(incomplete(
            data,
            requested,
            &format!("{} of {} reply expansions", expanded.len(), selected.len()),
        ));
    }
    Ok(expanded)
}

fn check_note(params: &CommentParams, requested: &XiaohongshuRef) -> Result<(), AttemptFailure> {
    if params.note_id == requested.note_id() {
        return Ok(());
    }
    Err(runtime(format!(
        "Xiaohongshu answered comments of note `{}` for xiaohongshu:{requested}",
        params.note_id
    )))
}

/// Explains a read that ended before it had every comment page or reply page it needed.
fn incomplete(data: &CommentsData, requested: &XiaohongshuRef, missing: &str) -> AttemptFailure {
    let on_note = is_note_page(&data.page.url, requested);
    unfinished_read(&data.page, data.timed_out, on_note, || {
        format!(
            "Xiaohongshu returned {missing} before the read deadline on {}",
            describe(&data.page)
        )
    })
    .unwrap_or_else(|| {
        runtime(format!(
            "the Xiaohongshu page logic read {missing} without timing out"
        ))
    })
}

fn decode_comment(comment: &RawComment, expanded: Option<&CommentsPage>) -> XiaohongshuComment {
    let mut seen = HashSet::new();
    let replies = comment
        .sub_comments
        .iter()
        .chain(expanded.into_iter().flat_map(|page| &page.comments))
        .filter(|reply| seen.insert(reply.id.as_str()))
        .map(|reply| decode_reply(reply, &comment.id))
        .collect();
    XiaohongshuComment {
        id: comment.id.clone(),
        author: text(comment.user_info.nickname.as_ref()),
        author_id: text(comment.user_info.user_id.as_ref()),
        text: comment.content.clone().unwrap_or_default(),
        likes: count_text(comment.like_count.as_ref()),
        published: comment.create_time.and_then(beijing_time),
        ip_location: text(comment.ip_location.as_ref()),
        reply_count: count_text(comment.sub_comment_count.as_ref()),
        replies,
        replies_has_more: expanded.map_or(comment.sub_comment_has_more, |page| page.has_more),
    }
}

fn decode_reply(reply: &RawComment, root: &str) -> XiaohongshuReply {
    XiaohongshuReply {
        id: reply.id.clone(),
        author: text(reply.user_info.nickname.as_ref()),
        author_id: text(reply.user_info.user_id.as_ref()),
        text: reply.content.clone().unwrap_or_default(),
        likes: count_text(reply.like_count.as_ref()),
        published: reply.create_time.and_then(beijing_time),
        ip_location: text(reply.ip_location.as_ref()),
        reply_to: reply
            .target_comment
            .as_ref()
            .map(|target| target.id.trim())
            .filter(|id| !id.is_empty())
            .unwrap_or(root)
            .to_owned(),
    }
}

fn text(value: Option<&String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
#[path = "xiaohongshu_browser_comments_tests.rs"]
mod tests;
