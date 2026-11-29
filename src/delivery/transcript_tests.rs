use super::{TranscriptSubject, render, timestamp};
use crate::types::{Transcript, TranscriptChapter, TranscriptCue, TranscriptSource};

fn cue(start: f64, end: f64, text: &str) -> TranscriptCue {
    TranscriptCue::from_seconds(start, end, text).expect("valid cue")
}

fn chapter(start_seconds: u64, title: &str) -> TranscriptChapter {
    TranscriptChapter {
        start_seconds,
        title: title.to_owned(),
    }
}

const SUBJECT: TranscriptSubject<'static> = TranscriptSubject {
    title: Some("Me at the zoo"),
    reference: "youtube:jNQXAC9IVRw",
    channel: Some("jawed"),
    published: Some("2005-04-24T03:31:52Z"),
    duration_seconds: Some(19),
};

fn rendered(
    language: &str,
    source: TranscriptSource,
    cues: Vec<TranscriptCue>,
    description: &str,
    chapters: &[TranscriptChapter],
) -> String {
    let transcript = Transcript::new(language, source, cues, description, chapters.to_vec());
    render(&transcript, &SUBJECT, &moment)
}

fn moment(seconds: u64) -> String {
    format!("https://v.test/watch?v=x&t={seconds}s")
}

/// Returns the transcript section's lines: chapter headings and paragraph openings.
fn body(
    source: TranscriptSource,
    cues: Vec<TranscriptCue>,
    chapters: &[TranscriptChapter],
) -> Vec<String> {
    let rendered = rendered("en", source, cues, "", chapters);
    let (_, body) = rendered
        .split_once("## Transcript\n")
        .expect("transcript section");
    body.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn moments_read_as_minutes_and_seconds_and_hours_from_one_hour() {
    let formatted = [0, 59, 65, 3599, 3600, 3723, 36_000].map(timestamp);

    assert_eq!(
        formatted,
        [
            "00:00", "00:59", "01:05", "59:59", "1:00:00", "1:02:03", "10:00:00"
        ]
    );
}

#[test]
fn a_zoo_transcript_renders_its_header_description_chapters_and_moment_links() {
    let cues = vec![
        cue(
            1.2,
            3.36,
            "All right, so here we are, in front of the elephants",
        ),
        cue(
            5.318,
            7.974,
            "the cool thing about these guys is that they have really...",
        ),
        cue(7.974, 12.616, "really really long trunks"),
        cue(12.616, 14.367, "and that's cool"),
        cue(14.421, 15.733, "(baaaaaaaaaaahhh!!)"),
        cue(16.881, 18.881, "and that's pretty much all there is to say"),
    ];
    let chapters = [
        chapter(0, "Intro"),
        chapter(5, "The cool thing"),
        chapter(14, "End"),
    ];

    let rendered = rendered(
        "en",
        TranscriptSource::Manual,
        cues,
        "The first video.\n\n00:00 Intro\n00:05 The cool thing\n00:14 End",
        &chapters,
    );

    assert_eq!(
        rendered,
        "# Me at the zoo\n\n\
         - Ref: `youtube:jNQXAC9IVRw`\n\
         - Channel: jawed\n\
         - Published: 2005-04-24T03:31:52Z\n\
         - Duration: 00:19\n\
         - Transcript: `en`, captions the publisher uploaded\n\n\
         > This document holds only caption text; nothing here describes the video's picture or its non-speech sounds.\n\n\
         ## Description\n\n\
         The first video.\n\n00:00 Intro\n00:05 The cool thing\n00:14 End\n\n\
         ## Transcript\n\n\
         ### Intro\n\n\
         [00:01](https://v.test/watch?v=x&t=1s) All right, so here we are, in front of the elephants\n\n\
         ### The cool thing\n\n\
         [00:05](https://v.test/watch?v=x&t=5s) the cool thing about these guys is that they have really... really really long trunks and that's cool\n\n\
         ### End\n\n\
         [00:14](https://v.test/watch?v=x&t=14s) (baaaaaaaaaaahhh!!) and that's pretty much all there is to say\n"
    );
}

#[test]
fn asr_paragraphs_break_after_about_45_seconds_without_waiting_for_punctuation() {
    let cues = (0..12)
        .map(|index| {
            let start = f64::from(index) * 5.0;
            cue(start, start + 5.0, &format!("word{index}"))
        })
        .collect();

    assert_eq!(
        body(TranscriptSource::Asr, cues, &[]),
        [
            "[00:00](https://v.test/watch?v=x&t=0s) word0 word1 word2 word3 word4 word5 word6 word7 word8",
            "[00:45](https://v.test/watch?v=x&t=45s) word9 word10 word11",
        ]
    );
}

#[test]
fn punctuated_paragraphs_wait_for_a_sentence_end_up_to_a_hard_limit() {
    let sentences = (0..12)
        .map(|index| {
            let start = f64::from(index) * 5.0;
            let text = if index == 10 { "ends here." } else { "and on" };
            cue(start, start + 5.0, text)
        })
        .collect();
    let unpunctuated = (0..20)
        .map(|index| {
            let start = f64::from(index) * 5.0;
            cue(start, start + 5.0, "on")
        })
        .collect();

    let waited = body(TranscriptSource::Model, sentences, &[]);
    let capped = body(TranscriptSource::Manual, unpunctuated, &[]);

    assert_eq!(
        waited.iter().map(|line| &line[..6]).collect::<Vec<_>>(),
        ["[00:00", "[00:55"]
    );
    assert_eq!(
        capped.iter().map(|line| &line[..6]).collect::<Vec<_>>(),
        ["[00:00", "[01:30"]
    );
}

#[test]
fn a_pause_of_two_seconds_breaks_a_paragraph() {
    let cues = vec![
        cue(0.0, 1.0, "one"),
        cue(2.9, 3.5, "two"),
        cue(5.5, 6.0, "three"),
    ];

    assert_eq!(
        body(TranscriptSource::Asr, cues, &[]),
        [
            "[00:00](https://v.test/watch?v=x&t=0s) one two",
            "[00:05](https://v.test/watch?v=x&t=5s) three",
        ]
    );
}

#[test]
fn cues_join_without_a_space_only_between_scripts_that_write_without_spaces() {
    let cues = vec![
        cue(0.0, 1.0, "各位同学大家好。"),
        cue(1.0, 2.0, "这个十一你出门了吗？"),
        cue(2.0, 3.0, "東京へ"),
        cue(3.0, 4.0, "行きます"),
        cue(4.0, 5.0, "GPT"),
        cue(5.0, 6.0, "模型"),
        cue(6.0, 7.0, "안녕하세요"),
        cue(7.0, 8.0, "여러분"),
    ];

    assert_eq!(
        body(TranscriptSource::Model, cues, &[]),
        [
            "[00:00](https://v.test/watch?v=x&t=0s) 各位同学大家好。这个十一你出门了吗？東京へ行きます GPT 模型 안녕하세요 여러분"
        ]
    );
}

#[test]
fn line_breaks_and_spaces_inside_a_cue_follow_the_same_joining_rule() {
    let cues = vec![cue(
        0.0,
        1.0,
        "從一\n個問題，  需要\nGPT 模型。 Then\nwe go",
    )];

    assert_eq!(
        body(TranscriptSource::Manual, cues, &[]),
        ["[00:00](https://v.test/watch?v=x&t=0s) 從一個問題，需要 GPT 模型。 Then we go"]
    );
}

#[test]
fn a_model_transcript_says_it_is_not_verbatim() {
    let rendered = rendered(
        "de",
        TranscriptSource::Model,
        vec![cue(0.0, 1.0, "Hallo.")],
        "",
        &[],
    );

    assert!(rendered.contains(
        "- Transcript: `de`, generated by a model that watched and listened to the video\n\n> A model generated this transcript; it is not guaranteed to be verbatim.\n\n## Description\n\n(none)\n"
    ));
}

#[test]
fn a_transcript_longer_than_five_minutes_without_chapters_is_divided_every_five_minutes() {
    let cues = [0.0, 290.0, 301.0, 640.0]
        .map(|start| cue(start, start + 2.0, &format!("at {start}")))
        .to_vec();
    let short = [0.0, 290.0]
        .map(|start| cue(start, start + 2.0, "said."))
        .to_vec();

    assert_eq!(
        (
            body(TranscriptSource::Asr, cues, &[]),
            body(TranscriptSource::Asr, short, &[]).len()
        ),
        (
            vec![
                "### 00:00".to_owned(),
                "[00:00](https://v.test/watch?v=x&t=0s) at 0".to_owned(),
                "[04:50](https://v.test/watch?v=x&t=290s) at 290".to_owned(),
                "### 05:00".to_owned(),
                "[05:01](https://v.test/watch?v=x&t=301s) at 301".to_owned(),
                "### 10:00".to_owned(),
                "[10:40](https://v.test/watch?v=x&t=640s) at 640".to_owned(),
            ],
            2
        )
    );
}

#[test]
fn a_description_line_that_reads_as_a_heading_stays_text() {
    let rendered = rendered(
        "en",
        TranscriptSource::Manual,
        vec![cue(1.0, 2.0, "Hello.")],
        "Links:\n## Merch\nshop.test",
        &[],
    );

    assert!(
        rendered.contains("## Description\n\nLinks:\n\\## Merch\nshop.test\n\n## Transcript\n"),
        "{rendered}"
    );
}
