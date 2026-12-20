//! The guide: the entry and its topics, each written in one Markdown file under `guide/` and
//! embedded at build time, so the guide an agent reads always describes the binary it runs.

use thiserror::Error;

use crate::types::Platform;

const ENTRY: &str = include_str!("guide/entry.md");
/// What holds for every platform. It is no topic of its own: it comes before the first platform
/// topic a command prints.
const PLATFORM_SHARED: &str = include_str!("guide/platforms/shared.md");

/// Hard UTF-8 byte cap for a single `forager skill show` output, including the trailing newline
/// written to stdout, so one call stays below coding agents' high-loss tool output truncation.
const MAX_SHOW_BYTES: usize = 15_000;

/// Single-unit UTF-8 byte cap for the entry or any single topic (including `platforms/shared.md`
/// when prepended to a platform topic) plus the trailing newline.
#[cfg(test)]
const MAX_SINGLE_RENDERED_BYTES: usize = 6_500;

/// Why `forager skill show` refused to print the requested topics in one call.
#[derive(Clone, Debug, Eq, PartialEq, Error)]
pub(crate) enum ShowError {
    #[error(
        "{topic_count} topics render to {rendered_bytes} bytes, exceeding the \
         {limit_bytes}-byte limit"
    )]
    TooLarge {
        topic_count: usize,
        rendered_bytes: usize,
        limit_bytes: usize,
        batches: Vec<Vec<Topic>>,
    },
}

impl ShowError {
    /// The next step for a caller: the requested topics split into ordered batches that each fit
    /// within the single-call output limit.
    pub(crate) fn hint(&self) -> String {
        let Self::TooLarge { batches, .. } = self;
        let commands = batches
            .iter()
            .map(|batch| {
                let names = batch
                    .iter()
                    .map(|topic| topic.name())
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("`forager skill show {names}`")
            })
            .collect::<Vec<_>>();
        format!("run smaller batches: {}", commands.join(" then "))
    }
}

/// A topic of the guide, which `forager skill show <topic>` prints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Topic {
    DirectRetrieval,
    OrdinarySearch,
    Diagnostics,
    Feedback,
    Platform(Platform),
}

impl Topic {
    /// Every topic, in the order `forager skill show --list` prints them.
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        [
            Self::DirectRetrieval,
            Self::OrdinarySearch,
            Self::Diagnostics,
            Self::Feedback,
        ]
        .into_iter()
        .chain(Platform::ALL.map(Self::Platform))
    }

    /// The name a command gives the topic by.
    pub(crate) fn name(self) -> String {
        match self {
            Self::DirectRetrieval => "direct-retrieval".to_owned(),
            Self::OrdinarySearch => "ordinary-search".to_owned(),
            Self::Diagnostics => "diagnostics".to_owned(),
            Self::Feedback => "feedback".to_owned(),
            Self::Platform(platform) => format!("platforms/{}", platform.as_str()),
        }
    }

    /// The topic named `name`, if there is one.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::all().find(|topic| topic.name() == name)
    }

    fn text(self) -> &'static str {
        match self {
            Self::DirectRetrieval => include_str!("guide/direct-retrieval.md"),
            Self::OrdinarySearch => include_str!("guide/ordinary-search.md"),
            Self::Diagnostics => include_str!("guide/diagnostics.md"),
            Self::Feedback => include_str!("guide/feedback.md"),
            Self::Platform(platform) => match platform {
                Platform::Arxiv => include_str!("guide/platforms/arxiv.md"),
                Platform::Ssrn => include_str!("guide/platforms/ssrn.md"),
                Platform::Scholar => include_str!("guide/platforms/scholar.md"),
                Platform::Xiaohongshu => include_str!("guide/platforms/xiaohongshu.md"),
                Platform::X => include_str!("guide/platforms/x.md"),
                Platform::Hn => include_str!("guide/platforms/hn.md"),
                Platform::Youtube => include_str!("guide/platforms/youtube.md"),
                Platform::Polymarket => include_str!("guide/platforms/polymarket.md"),
                Platform::Reddit => include_str!("guide/platforms/reddit.md"),
            },
        }
    }
}

/// The entry when `topics` is empty; otherwise each distinct topic in first-appearance order,
/// with the text every platform shares once, before the first platform topic.
///
/// Fails with [`ShowError::TooLarge`] carrying ordered, cap-compliant batches when the rendered
/// output (including the trailing newline written to stdout) would exceed [`MAX_SHOW_BYTES`].
pub(crate) fn show(topics: &[Topic]) -> Result<String, ShowError> {
    if topics.is_empty() {
        return Ok(ENTRY.trim_end().to_owned());
    }
    let unique = deduplicate_ordered(topics);
    let rendered = render(&unique);
    let rendered_bytes = stdout_bytes(&rendered);
    if rendered_bytes <= MAX_SHOW_BYTES {
        return Ok(rendered);
    }
    let batches = split_batches(&unique, MAX_SHOW_BYTES);
    Err(ShowError::TooLarge {
        topic_count: unique.len(),
        rendered_bytes,
        limit_bytes: MAX_SHOW_BYTES,
        batches,
    })
}

fn deduplicate_ordered(topics: &[Topic]) -> Vec<Topic> {
    let mut unique = Vec::with_capacity(topics.len());
    for &topic in topics {
        if !unique.contains(&topic) {
            unique.push(topic);
        }
    }
    unique
}

fn render(topics: &[Topic]) -> String {
    let mut parts = Vec::new();
    let mut shared_shown = false;
    for &topic in topics {
        if matches!(topic, Topic::Platform(_)) && !shared_shown {
            parts.push(PLATFORM_SHARED.trim_end());
            shared_shown = true;
        }
        parts.push(topic.text().trim_end());
    }
    parts.join("\n\n")
}

fn stdout_bytes(text: &str) -> usize {
    text.len() + 1
}

fn split_batches(topics: &[Topic], limit_bytes: usize) -> Vec<Vec<Topic>> {
    let mut batches = Vec::new();
    let mut current = Vec::new();
    for &topic in topics {
        current.push(topic);
        if current.len() > 1 && stdout_bytes(&render(&current)) > limit_bytes {
            let overflow = current.pop().expect("non-empty batch");
            batches.push(current);
            current = vec![overflow];
        }
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
