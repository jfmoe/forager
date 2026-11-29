//! Transcribe on `gemini_api`: the structured output the model must return, checked and read
//! as a model transcript.
//!
//! The model answers in a JSON schema: a language and timed segments in seconds from the start
//! of the video. Output that is not valid JSON in that shape, or a segment that is no valid cue,
//! fails the whole transcript: a partial transcript is never delivered. Segments past
//! the video's end, beyond a small tolerance, are dropped with a diagnostic.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::types::{
    PlatformItem, PlatformItemData, Transcript, TranscriptCue as Cue, TranscriptSource,
    transcript_chapters,
};

pub(super) const INSTRUCTION: &str = "Transcribe all speech in this video in the language spoken, without translating it. Split it into segments of one or two sentences, in order, and give each segment's start and end in seconds from the start of the video. Set `language` to the BCP 47 tag of the main spoken language. If nobody speaks, return no segments.";

// A model places segments by its own reading of the video, so its last end may overrun the
// duration the platform reports by a few seconds.
const DURATION_TOLERANCE_SECONDS: f64 = 5.0;

/// Asks for JSON in the transcript schema.
pub(super) fn generation_config() -> Value {
    json!({
        "responseMimeType": "application/json",
        "responseSchema": {
            "type": "OBJECT",
            "properties": {
                "language": {"type": "STRING"},
                "segments": {
                    "type": "ARRAY",
                    "items": {
                        "type": "OBJECT",
                        "properties": {
                            "start": {"type": "NUMBER"},
                            "end": {"type": "NUMBER"},
                            "text": {"type": "STRING"},
                        },
                        "required": ["start", "end", "text"],
                        "propertyOrdering": ["start", "end", "text"],
                    },
                },
            },
            "required": ["language", "segments"],
            "propertyOrdering": ["language", "segments"],
        },
    })
}

#[derive(Deserialize)]
struct ModelTranscript {
    language: String,
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    start: f64,
    end: f64,
    text: String,
}

/// A model transcript and the diagnostic of the segments it dropped.
pub(super) struct Read {
    pub(super) transcript: Transcript,
    pub(super) diagnostic: Option<String>,
}

/// Checks the model's output and reads it as the transcript of `video`, the item the metadata
/// check read, with its description and chapters; the error says why the output is no usable
/// transcript.
pub(super) fn read(output: &str, video: &PlatformItem) -> Result<Read, String> {
    let transcript = serde_json::from_str::<ModelTranscript>(output).map_err(|error| {
        format!("the model's transcript is not valid JSON in the requested schema: {error}")
    })?;
    let language = transcript.language.trim();
    if language.is_empty() {
        return Err("the model's transcript names no language".into());
    }
    let PlatformItemData::Youtube(data) = &video.data else {
        unreachable!("only YouTube videos are transcribed")
    };
    let limit = data.duration_seconds.map(|seconds| {
        f64::from(u32::try_from(seconds).unwrap_or(u32::MAX)) + DURATION_TOLERANCE_SECONDS
    });
    let mut dropped = 0;
    let mut cues = Vec::with_capacity(transcript.segments.len());
    for segment in transcript.segments {
        if limit.is_some_and(|limit| segment.end > limit) {
            dropped += 1;
            continue;
        }
        let cue = Cue::from_seconds(segment.start, segment.end, &segment.text)
            .map_err(|reason| format!("the model's transcript is invalid: {reason}"))?;
        cues.push(cue);
    }
    if cues.is_empty() {
        return Err("the model's transcript has no segment within the video".into());
    }
    let transcript = Transcript::new(
        language,
        TranscriptSource::Model,
        cues,
        data.description.as_deref().unwrap_or_default(),
        transcript_chapters(data.chapters.as_deref().unwrap_or_default()),
    );
    Ok(Read {
        transcript,
        diagnostic: (dropped > 0).then(|| {
            format!(
                "dropped {dropped} model transcript segment(s) that end past the video's {}-second length",
                data.duration_seconds.unwrap_or_default()
            )
        }),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::tests::{stored_segments, stored_transcript, zoo};
    use super::read;
    use crate::types::TranscriptSource;

    #[test]
    fn a_model_transcript_carries_its_video_chapters_and_drops_segments_past_the_end() {
        let read = read(&stored_transcript().to_string(), &zoo(Some(19))).expect("transcript");

        let transcript = &read.transcript;
        assert_eq!(
            (
                transcript.language(),
                transcript.source(),
                transcript.cues().len(),
                read.diagnostic.as_deref(),
            ),
            (
                "en",
                TranscriptSource::Model,
                3,
                Some(
                    "dropped 1 model transcript segment(s) that end past the video's 19-second length"
                ),
            )
        );
        assert_eq!(
            (
                transcript.description(),
                transcript.chapters()[0].title.as_str(),
                transcript.cues()[0].text(),
            ),
            (
                "The first video.",
                "Intro",
                "All right, so here we are, in front of the elephants."
            )
        );
    }

    #[test]
    fn output_that_is_no_complete_valid_transcript_is_refused() {
        let mut unnamed = stored_segments(&[]);
        unnamed
            .as_object_mut()
            .expect("transcript")
            .remove("language");
        let mut blank_language = stored_segments(&[0]);
        blank_language["language"] = json!(" ");
        let mut backwards = stored_segments(&[0]);
        backwards["segments"][0]["start"] = json!(3.0);
        backwards["segments"][0]["end"] = json!(2.0);
        let mut blank_text = stored_segments(&[0]);
        blank_text["segments"][0]["text"] = json!("  ");
        let refused = [
            r#"{"language": "en", "segments": [{"start": 1.0, "end": 2.0, "te"#.to_owned(),
            unnamed.to_string(),
            blank_language.to_string(),
            backwards.to_string(),
            blank_text.to_string(),
            stored_segments(&[]).to_string(),
            stored_segments(&[3]).to_string(),
        ]
        .map(|output| read(&output, &zoo(Some(19))).is_err());

        assert_eq!(refused, [true; 7]);
    }

    #[test]
    fn an_unknown_duration_keeps_every_segment() {
        // The stored segment that ends past the zoo video's real length.
        let read = read(&stored_segments(&[3]).to_string(), &zoo(None)).expect("transcript");

        assert_eq!((read.transcript.cues().len(), read.diagnostic), (1, None));
    }
}
