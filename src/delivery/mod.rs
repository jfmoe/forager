//! Body delivery: turns the body a route or Web Fetch handed over into the document a caller
//! reads. Pages pass through as they were extracted; discussions and transcripts are rendered
//! here from the structured content their routes read.

#[path = "thread.rs"]
mod thread;
#[path = "transcript.rs"]
mod transcript;

use crate::types::{Body, PlatformItem, PlatformItemData, PlatformRef};
use transcript::TranscriptSubject;

/// Renders the body of `item` as Markdown.
pub(crate) fn render(item: &PlatformItem, body: &Body) -> String {
    match body {
        Body::Markdown(markdown) => markdown.clone(),
        Body::Thread(thread) => thread::render(item, thread),
        Body::Transcript(body) => {
            let (PlatformRef::Youtube(video), PlatformItemData::Youtube(data)) =
                (&item.reference, &item.data)
            else {
                unreachable!("only YouTube routes read a transcript")
            };
            let reference = item.reference.to_string();
            let subject = TranscriptSubject {
                title: item.title.as_deref(),
                reference: &reference,
                channel: item.authors.first().map(String::as_str),
                published: item.published.as_deref(),
                duration_seconds: data.duration_seconds,
            };
            transcript::render(body, &subject, &|seconds| video.moment_url(seconds))
        }
    }
}
