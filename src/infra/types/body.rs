//! Bodies before delivery: what a route or Web Fetch read, in the form the delivery group
//! writes. A page is Markdown as it was extracted; a discussion and a transcript are the
//! structured content forager renders itself.

use super::platform::{TranscriptInfo, TranscriptSource};

#[derive(Clone, Debug, PartialEq, Eq)]
/// One item's body, as a route or Web Fetch handed it over.
pub enum Body {
    /// Markdown delivered as it was read.
    Markdown(String),
    /// A post's own text as Markdown, which delivery heads with the item's title.
    Post(String),
    /// A discussion: the item is its root, these are its comments.
    Thread(Thread),
    /// The timed text of a video.
    Transcript(Transcript),
}

impl Body {
    /// Whether the delivered file holds the item's own text, as a post's and a discussion's do.
    #[must_use]
    pub fn holds_item_text(&self) -> bool {
        matches!(self, Self::Post(_) | Self::Thread(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// The comments of a discussion in reading order, each reply after its parent.
pub struct Thread {
    pub comments: Vec<ThreadComment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One comment of a discussion.
pub struct ThreadComment {
    /// The comment's platform ID, without a type prefix.
    pub id: String,
    /// The reply depth; top-level comments are at 0.
    pub depth: usize,
    pub author: Option<String>,
    pub published: Option<String>,
    pub score: Option<i64>,
    pub permalink: Option<String>,
    /// The body as Markdown; `None` for a comment without text, such as a deleted one, which
    /// keeps its place so its replies keep their parent.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// The timed text of one video in one language, from one source, with the description and
/// chapters its document carries.
pub struct Transcript {
    language: String,
    source: TranscriptSource,
    cues: Vec<TranscriptCue>,
    description: String,
    chapters: Vec<TranscriptChapter>,
}

impl Transcript {
    /// Orders the cues by their start.
    #[must_use]
    pub fn new(
        language: &str,
        source: TranscriptSource,
        mut cues: Vec<TranscriptCue>,
        description: &str,
        chapters: Vec<TranscriptChapter>,
    ) -> Self {
        cues.sort_by_key(|cue| cue.start_ms);
        Self {
            language: language.to_owned(),
            source,
            cues,
            description: description.to_owned(),
            chapters,
        }
    }

    #[must_use]
    pub fn language(&self) -> &str {
        &self.language
    }

    #[must_use]
    pub const fn source(&self) -> TranscriptSource {
        self.source
    }

    /// The cues in order of their start.
    #[must_use]
    pub fn cues(&self) -> &[TranscriptCue] {
        &self.cues
    }

    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    #[must_use]
    pub fn chapters(&self) -> &[TranscriptChapter] {
        &self.chapters
    }

    /// What the transcript holds.
    #[must_use]
    pub fn info(&self) -> TranscriptInfo {
        TranscriptInfo {
            language: self.language.clone(),
            source: self.source,
            cues: self.cues.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// A chapter of a video: where it starts and its title.
pub struct TranscriptChapter {
    pub start_seconds: u64,
    pub title: String,
}

/// One timed piece of text, in milliseconds from the start of the video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptCue {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

impl TranscriptCue {
    /// Builds a cue from times in seconds. Cues may overlap and leave silent gaps; each one
    /// needs finite, non-negative times, an end no earlier than its start, and text. Line
    /// breaks and runs of spaces in the text fold by the rule that joins cues.
    ///
    /// # Errors
    ///
    /// Says why the cue is not usable.
    pub fn from_seconds(start: f64, end: f64, text: &str) -> Result<Self, String> {
        let text = fold_spaces(text);
        if text.is_empty() {
            return Err(format!("the cue at {start}s has no text"));
        }
        let (Some(start_ms), Some(end_ms)) = (milliseconds(start), milliseconds(end)) else {
            return Err(format!(
                "the cue `{text}` has an invalid time ({start}s to {end}s)"
            ));
        };
        if end_ms < start_ms {
            return Err(format!(
                "the cue `{text}` ends ({end}s) before it starts ({start}s)"
            ));
        }
        Ok(Self {
            start_ms,
            end_ms,
            text,
        })
    }

    #[must_use]
    pub const fn start_ms(&self) -> u64 {
        self.start_ms
    }

    #[must_use]
    pub const fn end_ms(&self) -> u64 {
        self.end_ms
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

const MAX_EXACT_MILLISECONDS: f64 = 9_007_199_254_740_992.0;

fn milliseconds(seconds: f64) -> Option<u64> {
    let milliseconds = (seconds * 1000.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is finite, non-negative, and below 2^53"
    )]
    (0.0..MAX_EXACT_MILLISECONDS)
        .contains(&milliseconds)
        .then_some(milliseconds as u64)
}

/// Folds the whitespace of a text: its words join by [`push_joined`].
fn fold_spaces(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        push_joined(&mut folded, word);
    }
    folded
}

/// Appends `next` to `text`, with a space between them unless [`needs_space`] says none.
pub(crate) fn push_joined(text: &mut String, next: &str) {
    if !text.is_empty() && needs_space(text, next) {
        text.push(' ');
    }
    text.push_str(next);
}

/// Says whether two joined pieces of text need a space between them: Chinese and Japanese text, with its
/// full-width punctuation, runs on without spaces; every other script, Korean included, keeps one.
fn needs_space(before: &str, after: &str) -> bool {
    let unspaced = |character: Option<char>| character.is_some_and(writes_without_spaces);
    !(unspaced(before.chars().next_back()) && unspaced(after.chars().next()))
}

fn writes_without_spaces(character: char) -> bool {
    matches!(
        character,
        '\u{3000}'..='\u{30FF}' // CJK punctuation, hiragana, katakana
            | '\u{3100}'..='\u{312F}' // bopomofo
            | '\u{3400}'..='\u{4DBF}' // CJK extension A
            | '\u{4E00}'..='\u{9FFF}' // CJK unified ideographs
            | '\u{F900}'..='\u{FAFF}' // CJK compatibility ideographs
            | '\u{FF00}'..='\u{FFEF}' // full-width forms
            | '\u{20000}'..='\u{3134F}' // CJK extensions B to G
    )
}

#[cfg(test)]
mod tests {
    use super::TranscriptCue;

    #[test]
    fn cues_need_text_and_ordered_finite_non_negative_times() {
        let checked = [
            TranscriptCue::from_seconds(1.2, 3.36, "  elephants ")
                .map(|cue| (cue.start_ms, cue.end_ms, cue.text)),
            TranscriptCue::from_seconds(2.0, 2.0, "instant")
                .map(|cue| (cue.start_ms, cue.end_ms, cue.text)),
        ];
        let rejected = [
            TranscriptCue::from_seconds(1.0, 2.0, " \n "),
            TranscriptCue::from_seconds(-0.5, 2.0, "early"),
            TranscriptCue::from_seconds(f64::NAN, 2.0, "unknown"),
            TranscriptCue::from_seconds(1.0, f64::INFINITY, "endless"),
            TranscriptCue::from_seconds(3.0, 2.0, "backwards"),
        ]
        .map(|cue| cue.is_err());

        assert_eq!(
            checked,
            [
                Ok((1200, 3360, "elephants".to_owned())),
                Ok((2000, 2000, "instant".to_owned()))
            ]
        );
        assert_eq!(rejected, [true; 5]);
    }
}
