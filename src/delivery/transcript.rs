//! Transcripts: one timed text of a video rendered as a Markdown document.
//!
//! The renderer knows no platform: it takes the item's header fields, the transcript a route
//! handed over, and a function that turns a moment of the video into a URL. The document is
//! divided into sections by the video's chapters or, without chapters, every five minutes once
//! it runs longer than that. It breaks paragraphs at section boundaries, after about 45
//! seconds, and at a pause of two seconds; punctuated text prefers to break at a sentence end.

use std::fmt::Write as _;

use crate::types::{Transcript, TranscriptChapter, TranscriptCue, TranscriptSource, push_joined};

const PARAGRAPH_SPAN_MS: u64 = 45_000;
// A punctuated paragraph that finds no sentence end still breaks here.
const MAX_PARAGRAPH_SPAN_MS: u64 = 90_000;
const PAUSE_MS: u64 = 2_000;
/// The span of a section of a transcript without chapters.
const TIME_MARK_SECONDS: u64 = 300;
const SENTENCE_ENDS: [char; 8] = ['.', '?', '!', '…', '。', '？', '！', '؟'];
const CLOSING_MARKS: [char; 6] = ['"', '\'', ')', '”', '’', '」'];

/// The item fields the document header shows; a missing field is left out.
pub(super) struct TranscriptSubject<'a> {
    pub(super) title: Option<&'a str>,
    /// The item's ref, such as `youtube:jNQXAC9IVRw`.
    pub(super) reference: &'a str,
    pub(super) channel: Option<&'a str>,
    pub(super) published: Option<&'a str>,
    pub(super) duration_seconds: Option<u64>,
}

/// Renders `transcript` as a document: the header, the description, then the paragraphs under
/// their chapter headings, each opened by a link to its moment that `moment_url` builds from a
/// whole second.
pub(super) fn render(
    transcript: &Transcript,
    subject: &TranscriptSubject<'_>,
    moment_url: &dyn Fn(u64) -> String,
) -> String {
    let marks;
    let chapters = if transcript.chapters().is_empty() {
        marks = time_marks(transcript);
        &marks
    } else {
        transcript.chapters()
    };
    let paragraphs = paragraphs(transcript, chapters);
    let mut markdown = header(
        subject,
        transcript.language(),
        transcript.source(),
        transcript.description(),
    );
    markdown.push_str("## Transcript\n");
    let mut chapter = None;
    for paragraph in &paragraphs {
        if paragraph.chapter != chapter {
            chapter = paragraph.chapter;
            if let Some(index) = chapter {
                let _ = write!(markdown, "\n### {}\n", chapters[index].title);
            }
        }
        let seconds = paragraph.start_ms / 1000;
        let _ = write!(
            markdown,
            "\n[{}]({}) {}\n",
            timestamp(seconds),
            moment_url(seconds),
            paragraph.text
        );
    }
    markdown
}

/// Sections of five minutes for a transcript without chapters that runs longer than that,
/// each titled with its start; a shorter one has none.
fn time_marks(transcript: &Transcript) -> Vec<TranscriptChapter> {
    let last_start = transcript.cues().last().map_or(0, TranscriptCue::start_ms) / 1000;
    let last_end = transcript
        .cues()
        .iter()
        .map(TranscriptCue::end_ms)
        .max()
        .unwrap_or(0);
    if last_end <= TIME_MARK_SECONDS * 1000 {
        return Vec::new();
    }
    (0..=last_start / TIME_MARK_SECONDS)
        .map(|mark| {
            let start_seconds = mark * TIME_MARK_SECONDS;
            TranscriptChapter {
                start_seconds,
                title: timestamp(start_seconds),
            }
        })
        .collect()
}

/// Merges the cues into paragraphs; a chapter boundary or a pause always breaks one.
fn paragraphs(transcript: &Transcript, chapters: &[TranscriptChapter]) -> Vec<Paragraph> {
    let punctuated = transcript.source() != TranscriptSource::Asr;
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut open = false;
    let mut last_end_ms = 0;
    for cue in transcript.cues() {
        let chapter = chapter_at(chapters, cue.start_ms());
        let continues = open
            && paragraphs
                .last()
                .is_some_and(|paragraph| paragraph.chapter == chapter)
            && cue.start_ms().saturating_sub(last_end_ms) < PAUSE_MS;
        match paragraphs.last_mut() {
            Some(paragraph) if continues => push_joined(&mut paragraph.text, cue.text()),
            _ => paragraphs.push(Paragraph {
                chapter,
                start_ms: cue.start_ms(),
                text: cue.text().to_owned(),
            }),
        }
        last_end_ms = last_end_ms.max(cue.end_ms());
        let span = cue
            .end_ms()
            .saturating_sub(paragraphs.last().map_or(0, |p| p.start_ms));
        open = if punctuated {
            span < MAX_PARAGRAPH_SPAN_MS && (span < PARAGRAPH_SPAN_MS || !ends_sentence(cue.text()))
        } else {
            span < PARAGRAPH_SPAN_MS
        };
    }
    paragraphs
}
struct Paragraph {
    chapter: Option<usize>,
    start_ms: u64,
    text: String,
}

/// Returns the index of the chapter that holds a moment: the last one starting at or before it.
fn chapter_at(chapters: &[TranscriptChapter], moment_ms: u64) -> Option<usize> {
    chapters
        .iter()
        .rposition(|chapter| chapter.start_seconds.saturating_mul(1000) <= moment_ms)
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches(CLOSING_MARKS)
        .ends_with(SENTENCE_ENDS)
}

fn header(
    subject: &TranscriptSubject<'_>,
    language: &str,
    source: TranscriptSource,
    description: &str,
) -> String {
    let mut header = format!("# {}\n\n", subject.title.unwrap_or(subject.reference));
    let _ = writeln!(header, "- Ref: `{}`", subject.reference);
    if let Some(channel) = subject.channel {
        let _ = writeln!(header, "- Channel: {channel}");
    }
    if let Some(published) = subject.published {
        let _ = writeln!(header, "- Published: {published}");
    }
    if let Some(seconds) = subject.duration_seconds {
        let _ = writeln!(header, "- Duration: {}", timestamp(seconds));
    }
    let (origin, notice) = match source {
        TranscriptSource::Manual => (
            "captions the publisher uploaded",
            "This document holds only caption text; nothing here describes the video's picture or its non-speech sounds.",
        ),
        TranscriptSource::Asr => (
            "the platform's automatic speech recognition",
            "This document holds only caption text; nothing here describes the video's picture or its non-speech sounds.",
        ),
        TranscriptSource::Model => (
            "generated by a model that watched and listened to the video",
            "A model generated this transcript; it is not guaranteed to be verbatim.",
        ),
    };
    let _ = writeln!(header, "- Transcript: `{language}`, {origin}");
    let _ = write!(header, "\n> {notice}\n\n## Description\n\n");
    let description = description.trim();
    if description.is_empty() {
        header.push_str("(none)\n\n");
    } else {
        let _ = write!(header, "{description}\n\n");
    }
    header
}

/// Formats a moment as `mm:ss`, or `h:mm:ss` from one hour on.
fn timestamp(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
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
}
