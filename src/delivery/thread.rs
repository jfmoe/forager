//! Discussion files: an item and its comments as Markdown, for the platforms whose routes read
//! a whole discussion (Hacker News and Reddit).
//!
//! After the item's metadata and text comes `## Comments`, where each top-level comment is a
//! `###` section headed by its number, author, date, ref and reply count, so the outline is an
//! index of the discussion and the first comments are one line range. Replies follow as nested
//! list entries. Heading lines inside the item's or a comment's text are escaped, so a text
//! never opens a section of its own.

use std::fmt::Write as _;

use super::document::escape_headings;
use crate::types::{
    HnItemData, PlatformItem, PlatformItemData, RedditItemData, RedditThreadOrder, Thread,
    ThreadComment,
};

/// How one platform names the parts of a comment.
struct Style {
    /// The author as the file shows it.
    author: fn(Option<&str>) -> String,
    /// What a comment ID is prefixed with in its ref.
    prefix: &'static str,
    /// What a comment without a date shows in its place, if anything.
    undated: Option<&'static str>,
    missing_text: &'static str,
}

const HN: Style = Style {
    author: |author| author.unwrap_or("[unknown]").to_owned(),
    prefix: "hn:",
    undated: Some("undated"),
    missing_text: "*[no text]*",
};

const REDDIT: Style = Style {
    author: reddit_author,
    prefix: "t1_",
    undated: None,
    missing_text: "*[deleted or removed]*",
};

/// Renders the discussion file of `item`.
pub(super) fn render(item: &PlatformItem, thread: &Thread) -> String {
    let (mut markdown, style) = match &item.data {
        PlatformItemData::Hn(data) => (hn_header(item, data), &HN),
        PlatformItemData::Reddit(data) => (reddit_header(item, data), &REDDIT),
        _ => unreachable!("only the hn and reddit routes read a discussion"),
    };
    markdown.push_str("\n## Comments\n");
    let comments = &thread.comments;
    if comments.is_empty() {
        markdown.push_str("\nNo comments.\n");
        return markdown;
    }
    if let PlatformItemData::Reddit(data) = &item.data {
        let _ = writeln!(markdown, "\n{}", reddit_batch(data, comments.len()));
    }
    let mut number = 0;
    for (position, comment) in comments.iter().enumerate() {
        if comment.depth == 0 {
            number += 1;
            let replies = comments[position + 1..]
                .iter()
                .take_while(|reply| reply.depth > 0)
                .count();
            write_section(&mut markdown, style, comment, number, replies);
        } else {
            write_reply(&mut markdown, style, comment);
        }
    }
    markdown
}

fn hn_header(item: &PlatformItem, data: &HnItemData) -> String {
    let author = item.authors.first().map(String::as_str);
    let mut markdown = match &item.title {
        Some(title) => format!("# {title}\n\n"),
        None => format!("# Comment by {}\n\n", author.unwrap_or("an unknown user")),
    };
    let _ = writeln!(markdown, "- Ref: `{}` <{}>", item.reference, item.url);
    if let Some(link) = &data.link_url {
        let _ = writeln!(markdown, "- Link: <{link}>");
    }
    if let Some(story) = &data.story_ref {
        match &data.story_title {
            Some(title) => {
                let _ = writeln!(markdown, "- Story: {title} `{story}`");
            }
            None => {
                let _ = writeln!(markdown, "- Story: `{story}`");
            }
        }
    }
    if let Some(author) = author {
        let _ = writeln!(markdown, "- Author: {author}");
    }
    if let Some(points) = data.points {
        let _ = writeln!(markdown, "- Points: {points}");
    }
    if let Some(comments) = data.comments {
        let _ = writeln!(markdown, "- Comments: {comments}");
    }
    if let Some(published) = &item.published {
        let _ = writeln!(markdown, "- Published: {published}");
    }
    if let Some(text) = &data.text {
        let _ = writeln!(markdown, "\n{}", escape_headings(text));
    }
    markdown
}

fn reddit_header(item: &PlatformItem, data: &RedditItemData) -> String {
    let mut markdown = format!(
        "# {}\n\n- Ref: `{}` <{}>\n",
        item.title.as_deref().unwrap_or_default(),
        item.reference,
        item.url
    );
    if let Some(permalink) = &data.permalink {
        let _ = writeln!(markdown, "- Permalink: <{permalink}>");
    }
    if let Some(subreddit) = &data.subreddit {
        let _ = writeln!(markdown, "- Subreddit: r/{subreddit}");
    }
    let _ = writeln!(
        markdown,
        "- Author: {}",
        reddit_author(item.authors.first().map(String::as_str))
    );
    if let Some(link) = &data.link_url {
        let _ = writeln!(markdown, "- Link: <{link}>");
    }
    if let Some(score) = data.score {
        let _ = writeln!(markdown, "- Score: {score}");
    }
    if let Some(total) = data.comments {
        let _ = writeln!(markdown, "- Comments: {total}");
    }
    if let Some(published) = &item.published {
        let _ = writeln!(markdown, "- Published: {published}");
    }
    if let Some(text) = &data.text {
        let _ = writeln!(markdown, "\n{}", escape_headings(text));
    }
    markdown
}

/// The line that says the comments are the first batch the post page loaded, in which order
/// they come, and how many of the post's comments they are.
fn reddit_batch(data: &RedditItemData, delivered: usize) -> String {
    format!(
        "The first batch of comments the post page loaded, in {} order: {delivered} of {} comments{}.",
        order_name(
            data.order
                .expect("a reddit discussion item carries its order")
        ),
        data.comments.unwrap_or_default(),
        if data.has_more_comments == Some(true) {
            "; Reddit has more that this file does not hold"
        } else {
            ""
        }
    )
}

fn reddit_author(author: Option<&str>) -> String {
    author.map_or_else(|| "[deleted]".to_owned(), |author| format!("u/{author}"))
}

/// How the discussion file names an order.
const fn order_name(order: RedditThreadOrder) -> &'static str {
    match order {
        RedditThreadOrder::Top => "Reddit's top",
        RedditThreadOrder::Best => "Reddit's best",
        RedditThreadOrder::New => "Reddit's new",
        RedditThreadOrder::Controversial => "Reddit's controversial",
        RedditThreadOrder::Old => "Reddit's old",
        RedditThreadOrder::Qa => "Reddit's Q&A",
    }
}

/// The parts of a comment's heading after its author: its score, its date and its ref, which
/// links to the comment's permalink when it has one and is code in a reply's list entry.
fn byline(style: &Style, comment: &ThreadComment, code: bool) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(score) = comment.score {
        parts.push(format!("{score} points"));
    }
    if let Some(published) = comment.published.as_deref().or(style.undated) {
        parts.push(published.to_owned());
    }
    let reference = format!("{}{}", style.prefix, comment.id);
    parts.push(match &comment.permalink {
        Some(permalink) => format!("[{reference}]({permalink})"),
        None if code => format!("`{reference}`"),
        None => reference,
    });
    parts
}

fn text(style: &Style, comment: &ThreadComment) -> String {
    comment
        .text
        .as_deref()
        .map_or_else(|| style.missing_text.to_owned(), escape_headings)
}

/// Writes a top-level comment as a section.
fn write_section(
    markdown: &mut String,
    style: &Style,
    comment: &ThreadComment,
    number: usize,
    replies: usize,
) {
    let mut heading = vec![format!(
        "[{number}] {}",
        (style.author)(comment.author.as_deref())
    )];
    heading.extend(byline(style, comment, false));
    heading.push(match replies {
        1 => "1 reply".to_owned(),
        count => format!("{count} replies"),
    });
    let _ = writeln!(
        markdown,
        "\n### {}\n\n{}",
        heading.join(" · "),
        text(style, comment)
    );
}

/// Writes a reply as a list entry indented by its depth below the top level.
fn write_reply(markdown: &mut String, style: &Style, comment: &ThreadComment) {
    let indent = "  ".repeat(comment.depth - 1);
    let mut heading = vec![format!("**{}**", (style.author)(comment.author.as_deref()))];
    heading.extend(byline(style, comment, true));
    let _ = writeln!(markdown, "\n{indent}- {}\n", heading.join(" · "));
    for line in text(style, comment).lines() {
        if line.is_empty() {
            markdown.push('\n');
        } else {
            let _ = writeln!(markdown, "{indent}  {line}");
        }
    }
}
