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
mod tests {
    use super::*;

    #[test]
    fn every_topic_name_resolves_to_its_topic_and_an_unknown_name_to_none() {
        let resolved = Topic::all()
            .filter(|topic| Topic::parse(&topic.name()) != Some(*topic))
            .collect::<Vec<_>>();

        assert_eq!(
            (
                resolved,
                Topic::parse("platforms/hn"),
                Topic::parse("platforms/shared"),
                Topic::parse("invented"),
            ),
            (Vec::new(), Some(Topic::Platform(Platform::Hn)), None, None)
        );
    }

    #[test]
    fn no_topic_prints_the_entry_and_topics_print_in_the_order_given() {
        let entry = show(&[]);
        let two = show(&[Topic::Feedback, Topic::DirectRetrieval]);

        assert_eq!(
            (
                entry.starts_with("# forager\n"),
                two.starts_with(Topic::Feedback.text().trim_end()),
                two.find(Topic::DirectRetrieval.text().trim_end())
                    > two.find(Topic::Feedback.text().trim_end()),
                two.contains(PLATFORM_SHARED.trim_end()),
            ),
            (true, true, true, false)
        );
    }

    #[test]
    fn the_shared_platform_text_comes_once_before_the_first_platform_topic() {
        let shared = PLATFORM_SHARED.trim_end();
        let one = show(&[Topic::Platform(Platform::Hn)]);
        let mixed = show(&[
            Topic::Diagnostics,
            Topic::Platform(Platform::Hn),
            Topic::Platform(Platform::Reddit),
        ]);
        let hn = Topic::Platform(Platform::Hn).text().trim_end();

        assert_eq!(
            (
                one.starts_with(shared),
                one.matches(shared).count(),
                mixed.matches(shared).count(),
                mixed.find(Topic::Diagnostics.text().trim_end()) < mixed.find(shared),
                mixed.find(shared) < mixed.find(hn),
            ),
            (true, 1, 1, true, true)
        );
    }

    #[test]
    fn every_topic_command_in_the_guide_resolves_and_every_topic_is_reachable_from_the_entry() {
        let pages = std::iter::once((String::new(), show(&[])))
            .chain(Topic::all().map(|topic| (topic.name(), show(&[topic]))))
            .collect::<Vec<_>>();
        let pages = pages
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect::<Vec<_>>();

        let found = route_violations(&pages);

        assert!(
            found.is_empty(),
            "the guide ships inside the binary, so an agent reaches a topic only through a \
             `forager skill show` command written in the entry or a topic it reached; a relative \
             link points at a file the agent does not have. Fix the command, or name the topic \
             where an agent needs it: {found:#?}"
        );
    }

    #[test]
    fn a_topic_command_naming_no_topic_a_relative_link_and_an_unreachable_topic_are_reported() {
        let pages = [
            (
                "",
                "Run `forager skill show a` or `forager skill show a gone`; see \
                 [web](https://example.com/x.md) and [here](#part).",
            ),
            ("a", "Then `forager skill show --list` and [b](b.md)."),
            ("b", "Only [a link](a.md) leads here."),
        ];

        assert_eq!(
            route_violations(&pages),
            [
                "the entry: `forager skill show gone` names no topic",
                "a: relative link `b.md`",
                "b: relative link `a.md`",
                "b: no topic command from the entry reaches it",
            ]
        );
    }

    /// Each topic command in `pages` that names no page, each relative link, and each page that no
    /// chain of topic commands from the entry reaches. A page is a topic's name, or `""` for the
    /// entry, with the text an agent sees for it.
    fn route_violations(pages: &[(&str, &str)]) -> Vec<String> {
        let label = |name: &str| {
            if name.is_empty() {
                "the entry".to_owned()
            } else {
                name.to_owned()
            }
        };
        let mut found = Vec::new();
        let mut commands = Vec::new();
        for (name, text) in pages {
            let mut named = Vec::new();
            for topic in topic_commands(text) {
                if pages
                    .iter()
                    .any(|(page, _)| !page.is_empty() && *page == topic)
                {
                    named.push(topic);
                } else {
                    found.push(format!(
                        "{}: `forager skill show {topic}` names no topic",
                        label(name)
                    ));
                }
            }
            found.extend(
                relative_links(text)
                    .map(|target| format!("{}: relative link `{target}`", label(name))),
            );
            commands.push((*name, named));
        }
        let mut reached = vec![""];
        let mut pending = vec![""];
        while let Some(page) = pending.pop() {
            for (name, named) in &commands {
                if *name == page {
                    for topic in named {
                        if !reached.contains(topic) {
                            reached.push(topic);
                            pending.push(topic);
                        }
                    }
                }
            }
        }
        found.extend(
            pages
                .iter()
                .filter(|(name, _)| !reached.contains(name))
                .map(|(name, _)| {
                    format!(
                        "{}: no topic command from the entry reaches it",
                        label(name)
                    )
                }),
        );
        found
    }

    /// The topic names each `forager skill show` command in `text` gives, up to the end of its
    /// code span or line, leaving out options.
    fn topic_commands(text: &str) -> impl Iterator<Item = &str> {
        text.match_indices("forager skill show")
            .flat_map(move |(start, command)| {
                let rest = &text[start + command.len()..];
                let end = rest.find(['`', '\n']).unwrap_or(rest.len());
                rest[..end].split_whitespace()
            })
            .filter(|word| !word.starts_with('-'))
    }

    /// The targets of Markdown links in `text` that are neither web addresses nor anchors.
    fn relative_links(text: &str) -> impl Iterator<Item = &str> {
        text.match_indices("](")
            .filter_map(move |(start, opening)| {
                let rest = &text[start + opening.len()..];
                rest.find(')').map(|end| &rest[..end])
            })
            .filter(|target| {
                !["http://", "https://", "#"]
                    .iter()
                    .any(|prefix| target.starts_with(prefix))
            })
    }
}
