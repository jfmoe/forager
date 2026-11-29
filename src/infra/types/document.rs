//! The delivered document: a body written to a file, with what a caller needs to decide how
//! to read it.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
/// A body written to a local file: its length, a lead and an outline of its sections.
pub struct DeliveredDoc {
    pub path: String,
    /// The body's length in characters.
    pub chars: usize,
    pub lines: usize,
    /// The start of the first paragraph after any leading lines that hold only links.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<OutlineEntry>,
    /// How many headings the body has, when the outline lists fewer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_total: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
/// One section of a document: the lines from its heading to the line before the next heading
/// of the same or a higher level.
pub struct OutlineEntry {
    /// The heading's line, counted from 1.
    pub line: usize,
    /// The section's last line.
    pub end: usize,
    /// The section's length in characters, line breaks included.
    pub chars: usize,
    /// The heading as plain text.
    pub title: String,
    /// The heading's in-page anchor, for a deep link to the section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}
