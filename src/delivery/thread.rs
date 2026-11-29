//! Discussion files: an item and its comments as Markdown, for the platforms whose routes read
//! a whole discussion (Hacker News and Reddit).

use std::fmt::Write as _;

use crate::types::{
    HnItemData, PlatformItem, PlatformItemData, RedditItemData, RedditThreadOrder, Thread,
    ThreadComment,
};

/// Renders the discussion file of `item`: its metadata and text, then every comment indented by
/// depth.
pub(super) fn render(item: &PlatformItem, thread: &Thread) -> String {
    match &item.data {
        PlatformItemData::Hn(data) => hn(item, data, &thread.comments),
        PlatformItemData::Reddit(data) => reddit(item, data, &thread.comments),
        _ => unreachable!("only the hn and reddit routes read a discussion"),
    }
}

/// The Hacker News file: the root's metadata and body, then every comment with its author,
/// time, and ref.
fn hn(item: &PlatformItem, data: &HnItemData, comments: &[ThreadComment]) -> String {
    let mut markdown = String::new();
    let author = item.authors.first().map(String::as_str);
    match &item.title {
        Some(title) => {
            let _ = writeln!(markdown, "# {title}\n");
        }
        None => {
            let _ = writeln!(
                markdown,
                "# Comment by {}\n",
                author.unwrap_or("an unknown user")
            );
        }
    }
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
        let _ = writeln!(markdown, "\n{text}");
    }
    markdown.push_str("\n## Comments\n");
    if comments.is_empty() {
        markdown.push_str("\nNo comments.\n");
    }
    for comment in comments {
        let heading = format!(
            "**{}** · {} · `hn:{}`",
            comment.author.as_deref().unwrap_or("[unknown]"),
            comment.published.as_deref().unwrap_or("undated"),
            comment.id
        );
        write_comment(&mut markdown, comment, &heading, "*[no text]*");
    }
    markdown
}

/// The Reddit file: the post's metadata and text, then the page's comments with their author,
/// score, time, and permalink, under a line that says they are the first batch the page loaded,
/// in which order they come, and how many of the post's comments they are.
fn reddit(item: &PlatformItem, data: &RedditItemData, comments: &[ThreadComment]) -> String {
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
        reddit_author(item.authors.first())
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
        let _ = writeln!(markdown, "\n{text}");
    }
    markdown.push_str("\n## Comments\n");
    if comments.is_empty() {
        markdown.push_str("\nNo comments.\n");
        return markdown;
    }
    let _ = writeln!(
        markdown,
        "\nThe first batch of comments the post page loaded, in {} order: {} of {} comments{}.",
        order_name(
            data.order
                .expect("a reddit discussion item carries its order")
        ),
        comments.len(),
        data.comments.unwrap_or_default(),
        if data.has_more_comments == Some(true) {
            "; Reddit has more that this file does not hold"
        } else {
            ""
        }
    );
    for comment in comments {
        let mut heading = format!("**{}**", reddit_author(comment.author.as_ref()));
        if let Some(score) = comment.score {
            let _ = write!(heading, " · {score} points");
        }
        if let Some(published) = &comment.published {
            let _ = write!(heading, " · {published}");
        }
        match &comment.permalink {
            Some(permalink) => {
                let _ = write!(heading, " · [t1_{}]({permalink})", comment.id);
            }
            None => {
                let _ = write!(heading, " · `t1_{}`", comment.id);
            }
        }
        write_comment(&mut markdown, comment, &heading, "*[deleted or removed]*");
    }
    markdown
}

fn reddit_author(author: Option<&String>) -> String {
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

/// Writes one comment as a list entry indented by its depth: `heading`, then its text, or
/// `missing` when it has none.
fn write_comment(markdown: &mut String, comment: &ThreadComment, heading: &str, missing: &str) {
    let indent = "  ".repeat(comment.depth);
    let _ = writeln!(markdown, "\n{indent}- {heading}\n");
    let text = comment.text.as_deref().unwrap_or(missing);
    for line in text.lines() {
        if line.is_empty() {
            markdown.push('\n');
        } else {
            let _ = writeln!(markdown, "{indent}  {line}");
        }
    }
}
