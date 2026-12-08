//! The guide: the entry and its topics, each written in one Markdown file under `guide/` and
//! embedded at build time, so the guide an agent reads always describes the binary it runs.

use crate::types::Platform;

const ENTRY: &str = include_str!("guide/entry.md");
/// What holds for every platform. It is no topic of its own: it comes before the first platform
/// topic a command prints.
const PLATFORM_SHARED: &str = include_str!("guide/platforms/shared.md");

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

/// The entry when `topics` is empty; otherwise each topic in the order given, with the text every
/// platform shares once, before the first platform topic.
pub(crate) fn show(topics: &[Topic]) -> String {
    if topics.is_empty() {
        return ENTRY.trim_end().to_owned();
    }
    let mut parts = Vec::new();
    let mut shared_shown = false;
    for topic in topics {
        if matches!(topic, Topic::Platform(_)) && !shared_shown {
            parts.push(PLATFORM_SHARED.trim_end());
            shared_shown = true;
        }
        parts.push(topic.text().trim_end());
    }
    parts.join("\n\n")
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
