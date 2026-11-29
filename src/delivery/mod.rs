//! Body delivery: turns the body a route or Web Fetch handed over into the document a caller
//! reads. Pages pass through as they were extracted; posts, discussions and transcripts are
//! rendered here from the structured content their routes read.

#[path = "document.rs"]
mod document;
#[path = "store.rs"]
mod store;
#[path = "thread.rs"]
mod thread;
#[path = "transcript.rs"]
mod transcript;

use crate::types::{Body, DeliveredDoc, PlatformItem, PlatformItemData, PlatformRef};
pub(crate) use store::{DeliveryError, Destination};
use transcript::TranscriptSubject;

/// Writes `markdown` exactly as given to a new file named after `stem` at `destination`, and
/// describes it: its length, its lead and the outline of its sections.
///
/// # Errors
///
/// The file cannot be written.
pub(crate) fn deliver(
    markdown: &str,
    stem: &str,
    destination: &Destination,
) -> Result<DeliveredDoc, DeliveryError> {
    let path = destination.write(stem, markdown)?;
    Ok(document::describe(&path.display().to_string(), markdown))
}

/// Renders the body of `item` as Markdown.
pub(crate) fn render(item: &PlatformItem, body: &Body) -> String {
    match body {
        Body::Markdown(markdown) => markdown.clone(),
        Body::Post(text) => post(item.title.as_deref(), text),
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

/// A post's file: its title as the one heading, then its text with every heading line escaped,
/// so the text never opens a section of its own.
fn post(title: Option<&str>, text: &str) -> String {
    [
        title
            .filter(|title| !title.is_empty())
            .map(|title| format!("# {title}")),
        (!text.is_empty()).then(|| document::escape_headings(text)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n")
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
