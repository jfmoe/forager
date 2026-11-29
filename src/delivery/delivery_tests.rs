use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{DeliveryError, Destination, deliver, render};
use crate::samples::sample_json;
use crate::types::{
    Body, ContentDepth, DeliveredDoc, HnItemData, HnItemType, HnThreadOrder, OutlineEntry,
    Platform, PlatformItem, PlatformItemData, PlatformRef, RedditItemData, RedditThreadOrder,
    Thread, ThreadComment, Transcript, TranscriptChapter, TranscriptCue, TranscriptSource,
    YoutubeItemData,
};

fn delivered(markdown: &str) -> DeliveredDoc {
    let directory = tempfile::tempdir().expect("a directory");
    let destination = Destination::out_dir(directory.path().to_path_buf()).expect("writable");
    deliver(markdown, "page", &destination).expect("delivered")
}

fn entry(line: usize, end: usize, chars: usize, title: &str) -> OutlineEntry {
    OutlineEntry {
        line,
        end,
        chars,
        title: title.to_owned(),
        anchor: None,
    }
}

#[test]
fn each_section_runs_from_its_heading_to_the_next_heading_of_its_level_or_higher() {
    let doc = delivered("# Title\n\nintro\n\n## A\n\ntext a\n\n### A.1\n\nx\n\n## B\n\ny\n");

    assert_eq!(
        (doc.chars, doc.lines, doc.outline, doc.outline_total),
        (
            50,
            15,
            vec![
                entry(1, 15, 50, "Title"),
                entry(5, 12, 26, "A"),
                entry(9, 12, 12, "A.1"),
                entry(13, 15, 8, "B"),
            ],
            None
        )
    );
}

fn anchored(line: usize, title: &str, anchor: Option<&str>) -> (usize, String, Option<String>) {
    (line, title.to_owned(), anchor.map(str::to_owned))
}

fn titles(doc: &DeliveredDoc) -> Vec<(usize, String, Option<String>)> {
    doc.outline
        .iter()
        .map(|entry| (entry.line, entry.title.clone(), entry.anchor.clone()))
        .collect()
}

fn rustdoc() -> String {
    sample_json("firecrawl/scrape-rustdoc.json")["data"]["markdown"]
        .as_str()
        .expect("markdown")
        .to_owned()
}

#[test]
fn outline_titles_are_plain_text_and_keep_the_anchor_their_links_carry() {
    let rustdoc = delivered(&rustdoc());
    let mdbook = delivered(
        sample_json("jina/read-mdbook.json")["data"]["content"]
            .as_str()
            .expect("content"),
    );

    assert_eq!(
        titles(&rustdoc)[..10],
        [
            anchored(7, "Vec", None),
            anchored(13, "Struct VecCopy item path", None),
            anchored(35, "Examples", Some("examples")),
            anchored(108, "Indexing", Some("indexing")),
            anchored(132, "Slicing", Some("slicing")),
            anchored(
                136,
                "Capacity and reallocation",
                Some("capacity-and-reallocation")
            ),
            anchored(140, "Guarantees", Some("guarantees")),
            anchored(144, "Implementations", Some("implementations")),
            anchored(148, "impl<T> Vec <T>", None),
            anchored(152, "pub const fn new() -> Vec <T>", Some("method.new")),
        ]
    );
    assert_eq!(
        titles(&mdbook)[..6],
        [
            anchored(1, "Keyboard shortcuts", None),
            anchored(20, "The Rust Programming Language", None),
            anchored(24, "What Is Ownership?", Some("what-is-ownership")),
            anchored(32, "The Stack and the Heap", Some("the-stack-and-the-heap")),
            anchored(48, "Ownership Rules", Some("ownership-rules")),
            anchored(56, "Variable Scope", Some("variable-scope")),
        ]
    );
    assert_eq!(
        titles(&mdbook)[6],
        anchored(90, "The String Type", Some("the-string-type"))
    );
}

#[test]
fn hash_lines_inside_fenced_or_indented_code_are_not_headings() {
    let doc = delivered(
        "# Install\n\n```sh\n# not a heading\n```\n\n~~~~\n## nor this\n```\n~~~~\n\n    # indented code\n\n#not-a-heading-either\n\n## Use\n",
    );

    assert_eq!(
        titles(&doc),
        [anchored(1, "Install", None), anchored(16, "Use", None)]
    );
}

#[test]
fn a_long_outline_lists_the_shallowest_levels_then_the_next_level_until_the_cap_with_its_total() {
    let doc = delivered(&rustdoc());

    // Levels one to three hold 11 headings; the first 14 of level four fill the cap, so the
    // level-three heading at 280 is listed and the level-four one at 300 is not.
    let lines = doc
        .outline
        .iter()
        .map(|entry| entry.line)
        .collect::<Vec<_>>();
    assert_eq!(
        (
            lines,
            doc.outline_total,
            doc.outline[1].end,
            doc.outline[18].end
        ),
        (
            vec![
                7, 13, 35, 108, 132, 136, 140, 144, 148, 152, 160, 172, 180, 192, 204, 212, 220,
                228, 232, 236, 248, 264, 280, 284, 292
            ],
            Some(101),
            518,
            279
        )
    );
}

#[test]
fn a_body_without_headings_has_no_outline_and_counts_characters_not_bytes() {
    let page = sample_json("firecrawl/scrape-community.json")["data"]["markdown"]
        .as_str()
        .expect("markdown")
        .to_owned();

    let doc = delivered(&page);

    assert_eq!(
        (
            doc.outline.is_empty(),
            doc.outline_total,
            doc.chars,
            page.len()
        ),
        (true, None, 1606, 2068)
    );
}

#[test]
fn the_lead_is_the_first_paragraph_after_the_leading_link_only_lines_as_plain_text() {
    let community = delivered(
        sample_json("firecrawl/scrape-community.json")["data"]["markdown"]
            .as_str()
            .expect("markdown"),
    );
    let rustdoc = delivered(&rustdoc());

    assert_eq!(
        (community.lead.as_deref(), rustdoc.lead.as_deref()),
        (
            Some("服务挂了第一时间叫醒你Uptime Kuma在线监控托管版"),
            Some("Summary Write 1.0.0 · Source")
        )
    );
}

#[test]
fn a_long_lead_is_cut_to_200_characters() {
    let doc = delivered(&format!(
        "[Home](https://a.test/)\n\n{}\nmore\n",
        "长".repeat(300)
    ));

    let lead = doc.lead.expect("a lead");
    assert_eq!((lead.chars().count(), lead.ends_with("长…")), (200, true));
}

fn files(directory: &Path) -> Vec<String> {
    let mut names = fs::read_dir(directory)
        .expect("a directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// Marks the file at `path` as last written eight days ago.
fn age(path: &Path) {
    let eight_days_ago = SystemTime::now() - Duration::from_hours(8 * 24);
    File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(eight_days_ago))
        .expect("age the file");
}

#[test]
fn each_delivery_writes_the_body_exactly_to_a_new_file_named_after_its_stem() {
    let directory = tempfile::tempdir().expect("a directory");
    let destination = Destination::out_dir(directory.path().join("docs")).expect("writable");
    let body = "# Title\n\n![a chart](https://a.test/chart.png) and [a link](https://a.test/)\n";

    let first = deliver(body, "hn:8863", &destination).expect("delivered");
    let second = deliver(body, "hn:8863", &destination).expect("delivered");

    let name = |doc: &DeliveredDoc| {
        Path::new(&doc.path)
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned()
    };
    assert_ne!(first.path, second.path);
    for doc in [&first, &second] {
        assert!(
            name(doc).starts_with("hn-8863-")
                && Path::new(&doc.path)
                    .extension()
                    .is_some_and(|extension| extension == "md"),
            "{}",
            doc.path
        );
        assert!(Path::new(&doc.path).starts_with(directory.path().join("docs")));
        assert_eq!(fs::read_to_string(&doc.path).expect("the file"), body);
    }
}

#[test]
fn writing_to_the_default_location_removes_its_week_old_files_but_never_an_out_dir_s() {
    let root = tempfile::tempdir().expect("a directory");
    let (cache, own) = (root.path().join("cache"), root.path().join("own"));
    fs::create_dir_all(&cache).expect("cache");
    fs::create_dir_all(&own).expect("own");
    for directory in [&cache, &own] {
        for name in ["old.md", "recent.md"] {
            fs::write(directory.join(name), "x").expect("a file");
        }
        age(&directory.join("old.md"));
    }

    deliver("body", "page", &Destination::Default(cache.clone())).expect("delivered");
    deliver(
        "body",
        "page",
        &Destination::out_dir(own.clone()).expect("writable"),
    )
    .expect("delivered");

    let kept = |directory: &Path| {
        files(directory)
            .into_iter()
            .filter(|name| !name.starts_with("page-"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (kept(&cache), kept(&own)),
        (
            vec!["recent.md".to_owned()],
            vec!["old.md".to_owned(), "recent.md".to_owned()]
        )
    );
}

#[test]
fn an_out_dir_that_cannot_be_written_is_refused_when_it_is_named() {
    let blocker = tempfile::NamedTempFile::new().expect("a file where the directory should be");

    let refused = Destination::out_dir(blocker.path().join("docs"));

    assert!(
        matches!(&refused, Err(DeliveryError::OutDir { path, .. }) if *path == blocker.path().join("docs")),
        "{refused:?}"
    );
}

fn comment(
    id: &str,
    depth: usize,
    author: Option<&str>,
    published: Option<&str>,
    text: Option<&str>,
) -> ThreadComment {
    ThreadComment {
        id: id.to_owned(),
        depth,
        author: author.map(str::to_owned),
        published: published.map(str::to_owned),
        score: None,
        permalink: None,
        text: text.map(str::to_owned),
    }
}

fn discussion() -> PlatformItem {
    let reference = PlatformRef::parse(Platform::Hn, "hn:1").expect("a ref");
    PlatformItem {
        url: reference.canonical_url(),
        reference,
        depth: ContentDepth::Thread,
        title: Some("Ask HN: Backups?".to_owned()),
        authors: vec!["alice".to_owned()],
        published: Some("2024-01-01T00:00:00Z".to_owned()),
        data: PlatformItemData::Hn(HnItemData {
            item_type: HnItemType::Story,
            link_url: None,
            points: Some(10),
            comments: Some(6),
            text: Some("# My setup\n\nHow do you back up?".to_owned()),
            text_chars: None,
            story_ref: None,
            story_title: None,
            parent_ref: None,
            comments_delivered: Some(6),
            order: Some(HnThreadOrder::RankedTopLevel),
        }),
    }
}

const DISCUSSION: &str = "# Ask HN: Backups?

- Ref: `hn:1` <https://news.ycombinator.com/item?id=1>
- Author: alice
- Points: 10
- Comments: 6
- Published: 2024-01-01T00:00:00Z

\\# My setup

How do you back up?

## Comments

### [1] bob · 2024-01-01T01:00:00Z · hn:2 · 2 replies

rsync

- **carol** · 2024-01-01T02:00:00Z · `hn:3`

  me too

  - **[unknown]** · undated · `hn:4`

    same

### [2] erin · 2024-01-01T03:00:00Z · hn:5 · 0 replies

\\# not a section

```
# a comment in code
```

### [3] [unknown] · undated · hn:6 · 0 replies

*[no text]*
";

#[test]
fn a_post_is_headed_by_its_title_and_its_own_heading_lines_open_no_section() {
    let text = "# My setup\n\nI use rsync.\n\n## Offsite\n\n```\n# a comment in code\n```";

    let file = render(&discussion(), &Body::Post(text.to_owned()));

    assert_eq!(
        (
            file.as_str(),
            delivered(&file)
                .outline
                .iter()
                .map(|entry| entry.title.clone())
                .collect::<Vec<_>>()
        ),
        (
            "# Ask HN: Backups?\n\n\\# My setup\n\nI use rsync.\n\n\\## Offsite\n\n```\n# a comment in code\n```",
            vec!["Ask HN: Backups?".to_owned()]
        )
    );
}

#[test]
fn each_top_level_comment_of_a_discussion_is_a_section_so_the_first_ones_are_one_range() {
    let thread = Thread {
        comments: vec![
            comment(
                "2",
                0,
                Some("bob"),
                Some("2024-01-01T01:00:00Z"),
                Some("rsync"),
            ),
            comment(
                "3",
                1,
                Some("carol"),
                Some("2024-01-01T02:00:00Z"),
                Some("me too"),
            ),
            comment("4", 2, None, None, Some("same")),
            comment(
                "5",
                0,
                Some("erin"),
                Some("2024-01-01T03:00:00Z"),
                Some("# not a section\n\n```\n# a comment in code\n```"),
            ),
            comment("6", 0, None, None, None),
        ],
    };

    let file = render(&discussion(), &Body::Thread(thread));
    let doc = delivered(&file);

    assert_eq!(
        (file.as_str(), doc.lead.as_deref()),
        (DISCUSSION, Some("# My setup"))
    );
    assert_eq!(
        doc.outline
            .iter()
            .map(|entry| (entry.line, entry.end, entry.title.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, 37, "Ask HN: Backups?"),
            (13, 37, "Comments"),
            (15, 26, "[1] bob · 2024-01-01T01:00:00Z · hn:2 · 2 replies"),
            (27, 34, "[2] erin · 2024-01-01T03:00:00Z · hn:5 · 0 replies"),
            (35, 37, "[3] [unknown] · undated · hn:6 · 0 replies"),
        ]
    );
}

#[test]
fn a_converted_pdf_is_outlined_by_its_numbered_sections_across_its_page_markers() {
    let doc = delivered(
        sample_json("firecrawl/scrape-pdf.json")["data"]["markdown"]
            .as_str()
            .expect("markdown"),
    );

    assert_eq!(
        (
            doc.outline
                .iter()
                .take(4)
                .map(|entry| (entry.line, entry.end, entry.title.as_str()))
                .collect::<Vec<_>>(),
            doc.outline.len(),
            doc.outline_total
        ),
        (
            vec![
                (1, 212, "Attention Is All You Need"),
                (35, 69, "Abstract"),
                (70, 95, "1 Introduction"),
                (96, 101, "2 Background"),
            ],
            25,
            Some(27)
        )
    );
}

#[test]
fn a_comment_s_discussion_is_headed_by_its_author_and_names_its_story_even_without_replies() {
    let mut item = discussion();
    let reference = PlatformRef::parse(Platform::Hn, "hn:8952").expect("a ref");
    item.url = reference.canonical_url();
    item.reference = reference;
    item.title = None;
    item.authors = vec!["brett".to_owned()];
    if let PlatformItemData::Hn(data) = &mut item.data {
        data.item_type = HnItemType::Comment;
        data.points = None;
        data.comments = None;
        data.text = Some("Root *comment*".to_owned());
        data.story_ref = PlatformRef::parse(Platform::Hn, "hn:8863").ok();
        data.story_title = Some("My YC app: Dropbox".to_owned());
    }

    let file = render(&item, &Body::Thread(Thread::default()));

    assert_eq!(
        file,
        "# Comment by brett\n\n\
         - Ref: `hn:8952` <https://news.ycombinator.com/item?id=8952>\n\
         - Story: My YC app: Dropbox `hn:8863`\n\
         - Author: brett\n\
         - Published: 2024-01-01T00:00:00Z\n\n\
         Root *comment*\n\n\
         ## Comments\n\n\
         No comments.\n"
    );
}

fn reddit_post(has_more_comments: bool) -> PlatformItem {
    let reference = PlatformRef::parse(Platform::Reddit, "reddit:1q2w3e4").expect("a ref");
    PlatformItem {
        url: reference.canonical_url(),
        reference,
        depth: ContentDepth::Thread,
        title: Some("Learning the example runtime feels slow".to_owned()),
        authors: vec!["example_poster".to_owned()],
        published: Some("2026-08-30T18:31:14Z".to_owned()),
        data: PlatformItemData::Reddit(RedditItemData {
            subreddit: Some("rust".to_owned()),
            permalink: Some(
                "https://www.reddit.com/r/rust/comments/1q2w3e4/learning_the_example_runtime/"
                    .to_owned(),
            ),
            score: Some(389),
            comments: Some(94),
            text: Some("I have written C for years.\n\n# Why".to_owned()),
            comments_delivered: Some(4),
            has_more_comments: Some(has_more_comments),
            order: Some(RedditThreadOrder::Best),
            ..RedditItemData::default()
        }),
    }
}

fn reddit_comments() -> Thread {
    let shown = |id: &str, depth, author, score, published, text| ThreadComment {
        score: Some(score),
        permalink: Some(format!(
            "https://www.reddit.com/r/rust/comments/1q2w3e4/comment/{id}/"
        )),
        ..comment(id, depth, Some(author), Some(published), Some(text))
    };
    Thread {
        comments: vec![
            shown(
                "c1top01",
                0,
                "example_one",
                156,
                "2026-08-30T19:48:51Z",
                "Did you try the [tutorial](https://example.org/tutorial)?",
            ),
            shown(
                "c1rep02",
                1,
                "example_two",
                89,
                "2026-08-31T01:55:59Z",
                "> helped\n\nSame here.",
            ),
            comment("c1gone5", 0, None, Some("2026-08-31T00:02:17Z"), None),
            shown(
                "c1orph6",
                1,
                "example_six",
                2,
                "2026-08-31T14:01:27Z",
                "What did they say?",
            ),
        ],
    }
}

const REDDIT_DISCUSSION: &str = "# Learning the example runtime feels slow

- Ref: `reddit:1q2w3e4` <https://www.reddit.com/comments/1q2w3e4/>
- Permalink: <https://www.reddit.com/r/rust/comments/1q2w3e4/learning_the_example_runtime/>
- Subreddit: r/rust
- Author: u/example_poster
- Score: 389
- Comments: 94
- Published: 2026-08-30T18:31:14Z

I have written C for years.

\\# Why

## Comments

The first batch of comments the post page loaded, in Reddit's best order: 4 of 94 comments.

### [1] u/example_one · 156 points · 2026-08-30T19:48:51Z · [t1_c1top01](https://www.reddit.com/r/rust/comments/1q2w3e4/comment/c1top01/) · 1 reply

Did you try the [tutorial](https://example.org/tutorial)?

- **u/example_two** · 89 points · 2026-08-31T01:55:59Z · [t1_c1rep02](https://www.reddit.com/r/rust/comments/1q2w3e4/comment/c1rep02/)

  > helped

  Same here.

### [2] [deleted] · 2026-08-31T00:02:17Z · t1_c1gone5 · 1 reply

*[deleted or removed]*

- **u/example_six** · 2 points · 2026-08-31T14:01:27Z · [t1_c1orph6](https://www.reddit.com/r/rust/comments/1q2w3e4/comment/c1orph6/)

  What did they say?
";

#[test]
fn a_reddit_discussion_says_which_batch_of_comments_it_holds_and_links_each_comment() {
    let file = render(&reddit_post(false), &Body::Thread(reddit_comments()));
    let more = render(&reddit_post(true), &Body::Thread(reddit_comments()));

    assert_eq!(
        (
            file.as_str(),
            more.lines()
                .find(|line| line.starts_with("The first batch")),
        ),
        (
            REDDIT_DISCUSSION,
            Some(
                "The first batch of comments the post page loaded, in Reddit's best order: 4 of 94 comments; Reddit has more that this file does not hold."
            ),
        )
    );
}

const ZOO_TRANSCRIPT: &str = "# Me at the zoo

- Ref: `youtube:jNQXAC9IVRw`
- Channel: jawed
- Published: 2005-04-24T03:31:52Z
- Duration: 00:19
- Transcript: `en`, captions the publisher uploaded

> This document holds only caption text; nothing here describes the video's picture or its non-speech sounds.

## Description

The first video on YouTube.

00:00 Intro
00:05 The cool thing
00:17 End

## Transcript

### Intro

[00:01](https://www.youtube.com/watch?v=jNQXAC9IVRw&t=1s) All right, so here we are, in front of the elephants

### The cool thing

[00:05](https://www.youtube.com/watch?v=jNQXAC9IVRw&t=5s) the cool thing about these guys is that they have really... really really long trunks and that's cool (baaaaaaaaaaahhh!!) and that's pretty much all there is to say
";

#[test]
fn a_transcript_is_headed_by_its_video_and_links_each_paragraph_to_its_moment() {
    let reference = PlatformRef::parse(Platform::Youtube, "youtube:jNQXAC9IVRw").expect("a ref");
    let video = PlatformItem {
        url: reference.canonical_url(),
        reference,
        depth: ContentDepth::FullText,
        title: Some("Me at the zoo".to_owned()),
        authors: vec!["jawed".to_owned()],
        published: Some("2005-04-24T03:31:52Z".to_owned()),
        data: PlatformItemData::Youtube(YoutubeItemData {
            channel_ref: None,
            snippet: None,
            snippet_chars: None,
            duration_seconds: Some(19),
            live_status: None,
            views: None,
            likes: None,
            comments: None,
            language: None,
            has_captions: None,
            caption_tracks: None,
            description: None,
            chapters: None,
            transcript: None,
            position: None,
        }),
    };
    let cues = [
        (
            1.2,
            3.36,
            "All right, so here we are, in front of the elephants",
        ),
        (
            5.318,
            7.974,
            "the cool thing about these guys is that they have really...",
        ),
        (7.974, 12.616, "really really long trunks"),
        (12.616, 14.367, "and that's cool"),
        (14.421, 15.733, "(baaaaaaaaaaahhh!!)"),
        (16.881, 18.881, "and that's pretty much all there is to say"),
    ]
    .map(|(start, end, text)| TranscriptCue::from_seconds(start, end, text).expect("a cue"));
    let chapters = [(0, "Intro"), (5, "The cool thing"), (17, "End")].map(|(start, title)| {
        TranscriptChapter {
            start_seconds: start,
            title: title.to_owned(),
        }
    });
    let transcript = Transcript::new(
        "en",
        TranscriptSource::Manual,
        cues.to_vec(),
        "The first video on YouTube.\n\n00:00 Intro\n00:05 The cool thing\n00:17 End",
        chapters.to_vec(),
    );

    assert_eq!(
        render(&video, &Body::Transcript(transcript)),
        ZOO_TRANSCRIPT
    );
}
