//! Transcripts: one timed text of a video rendered as a Markdown document.
//!
//! The renderer knows no platform: it takes the item's header fields, the transcript a route
//! handed over, and a function that turns a moment of the video into a URL. The document is
//! divided into sections by the video's chapters or, without chapters, every five minutes once
//! it runs longer than that. It breaks paragraphs at section boundaries, after about 45
//! seconds, and at a pause of two seconds; punctuated text prefers to break at a sentence end.

use std::fmt::Write as _;

use super::document::escape_headings;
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
        let _ = write!(header, "{}\n\n", escape_headings(description));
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
#[path = "transcript_tests.rs"]
mod tests;
