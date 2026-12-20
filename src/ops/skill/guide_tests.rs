use super::*;

#[test]
fn the_topics_are_the_branches_diagnostics_feedback_and_each_platform_by_its_id() {
    assert_eq!(
        (
            Topic::all().map(Topic::name).collect::<Vec<String>>(),
            Topic::parse("platforms/hn"),
            Topic::parse("ordinary-search"),
            Topic::parse("platforms/shared"),
            Topic::parse("invented"),
        ),
        (
            [
                "direct-retrieval",
                "ordinary-search",
                "diagnostics",
                "feedback",
                "platforms/arxiv",
                "platforms/ssrn",
                "platforms/scholar",
                "platforms/xiaohongshu",
                "platforms/x",
                "platforms/hn",
                "platforms/youtube",
                "platforms/polymarket",
                "platforms/reddit",
            ]
            .map(str::to_owned)
            .to_vec(),
            Some(Topic::Platform(Platform::Hn)),
            Some(Topic::OrdinarySearch),
            None,
            None,
        )
    );
}

#[test]
fn no_topic_prints_the_entry_and_topics_print_in_the_order_given() {
    let entry = show(&[]).expect("entry fits within cap");
    let two = show(&[Topic::Feedback, Topic::DirectRetrieval]).expect("two topics fit");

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
    let one = show(&[Topic::Platform(Platform::Hn)]).expect("one platform topic fits");
    let mixed = show(&[
        Topic::Diagnostics,
        Topic::Platform(Platform::Hn),
        Topic::Platform(Platform::Reddit),
    ])
    .expect("three topics fit");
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
fn repeated_topics_are_deduplicated_in_first_appearance_order() {
    let repeated_many = vec![Topic::Platform(Platform::Xiaohongshu); 10];
    assert_eq!(
        (
            show(&[
                Topic::Platform(Platform::Hn),
                Topic::Diagnostics,
                Topic::Platform(Platform::Hn),
                Topic::Diagnostics,
            ]),
            show(&repeated_many),
        ),
        (
            show(&[Topic::Platform(Platform::Hn), Topic::Diagnostics]),
            show(&[Topic::Platform(Platform::Xiaohongshu)]),
        )
    );
}

#[test]
fn entry_and_every_single_topic_stay_within_the_single_unit_byte_cap() {
    let entry = show(&[]).expect("entry stays within cap");
    let entry_bytes = entry.len() + 1;
    assert!(
        entry_bytes <= MAX_SINGLE_RENDERED_BYTES,
        "entry renders to {entry_bytes} bytes, limit {MAX_SINGLE_RENDERED_BYTES}"
    );
    for topic in Topic::all() {
        let text = show(&[topic]).expect("single topic stays within cap");
        let bytes = text.len() + 1;
        assert!(
            bytes <= MAX_SINGLE_RENDERED_BYTES,
            "{} renders to {bytes} bytes, limit {MAX_SINGLE_RENDERED_BYTES}",
            topic.name()
        );
    }
}

#[test]
fn every_pair_of_topics_stays_within_the_show_output_cap() {
    let all = Topic::all().collect::<Vec<_>>();
    for &first in &all {
        for &second in &all {
            let text = show(&[first, second]).expect("any pair stays within cap");
            let bytes = text.len() + 1;
            assert!(
                bytes <= MAX_SHOW_BYTES,
                "{} + {} renders to {bytes} bytes, limit {MAX_SHOW_BYTES}",
                first.name(),
                second.name()
            );
        }
    }
}

#[test]
fn an_over_cap_request_fails_with_ordered_greedy_batches_that_each_fit_the_cap() {
    let all = Topic::all().collect::<Vec<_>>();
    let error = show(&all).expect_err("all topics exceed output cap");
    let hint = error.hint();
    let ShowError::TooLarge {
        topic_count,
        rendered_bytes,
        limit_bytes,
        batches,
    } = error;

    assert_eq!(
        (topic_count, limit_bytes, rendered_bytes > limit_bytes),
        (all.len(), 15_000, true)
    );
    assert!(batches.len() >= 2, "expected multiple batches: {batches:?}");
    assert_eq!(
        batches.iter().flatten().copied().collect::<Vec<_>>(),
        all,
        "batches must preserve deduplicated topic order"
    );
    for batch in &batches {
        assert_ne!(batch.as_slice(), []);
        let text = show(batch).expect("each suggested batch must succeed");
        let bytes = text.len() + 1;
        assert!(
            bytes <= MAX_SHOW_BYTES,
            "batch {batch:?} rendered to {bytes} bytes, limit {MAX_SHOW_BYTES}"
        );
    }
    for window in batches.windows(2) {
        let mut combined = window[0].clone();
        combined.push(window[1][0]);
        assert!(
            matches!(show(&combined), Err(ShowError::TooLarge { .. })),
            "batch {:?} had room for {:?}",
            window[0],
            window[1][0]
        );
    }

    let commands = hint
        .strip_prefix("run smaller batches: ")
        .expect("hint prefix")
        .split(" then ")
        .map(|part| {
            part.strip_prefix("`forager skill show ")
                .and_then(|rest| rest.strip_suffix('`'))
                .expect("backticked forager skill show command")
                .split_whitespace()
                .map(|name| Topic::parse(name).expect("valid topic name"))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert_eq!(commands, batches);
}

#[test]
fn every_topic_command_in_the_guide_resolves_and_every_topic_is_reachable_from_the_entry() {
    let pages = std::iter::once((String::new(), show(&[]).expect("entry fits")))
        .chain(Topic::all().map(|topic| (topic.name(), show(&[topic]).expect("topic fits"))))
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
            relative_links(text).map(|target| format!("{}: relative link `{target}`", label(name))),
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
