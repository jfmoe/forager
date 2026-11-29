//! What a caller learns about a delivered file before opening it: its length, its lead and the
//! outline of its sections.
//!
//! Sections come from ATX headings outside fenced code; an indented line is never one, because
//! an ATX heading allows at most three spaces before it. The file itself is never changed: only
//! the outline's titles are reduced to plain text.

use crate::types::{DeliveredDoc, OutlineEntry};

/// The most entries an outline lists.
const OUTLINE_MAX_ENTRIES: usize = 25;
const LEAD_MAX_CHARS: usize = 200;
/// Link texts that only mark a heading's anchor, as rustdoc's `§`.
const ANCHOR_MARKS: [&str; 5] = ["", "§", "¶", "#", "🔗"];

/// Describes the file at `path` that holds `markdown`.
pub(super) fn describe(path: &str, markdown: &str) -> DeliveredDoc {
    let lines = markdown.lines().collect::<Vec<_>>();
    let headings = headings(&lines);
    let outline = outline(&lines, &headings);
    DeliveredDoc {
        path: path.to_owned(),
        chars: markdown.chars().count(),
        lines: lines.len(),
        lead: lead(&lines),
        outline_total: (outline.len() < headings.len()).then_some(headings.len()),
        outline,
    }
}

/// One ATX heading: its index in the lines, its level and its text.
struct Heading<'a> {
    index: usize,
    level: usize,
    text: &'a str,
}

/// The ATX headings of `lines` outside fenced code, in order.
fn headings<'a>(lines: &[&'a str]) -> Vec<Heading<'a>> {
    let mut fence = None;
    let mut headings = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some(open) = fence {
            if closes_fence(line, open) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = opens_fence(line) {
            fence = Some(open);
        } else if let Some((level, text)) = atx_heading(line) {
            headings.push(Heading { index, level, text });
        }
    }
    headings
}

/// The fence a line opens: its character and its length.
fn opens_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = indented_at_most_three(line)?;
    let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = trimmed.chars().take_while(|c| *c == marker).count();
    // A backtick fence's info string cannot hold a backtick.
    let info_ok = marker == '~' || !trimmed[length..].contains('`');
    (length >= 3 && info_ok).then_some((marker, length))
}

fn closes_fence(line: &str, (marker, length): (char, usize)) -> bool {
    indented_at_most_three(line).is_some_and(|trimmed| {
        let run = trimmed.chars().take_while(|c| *c == marker).count();
        run >= length && trimmed[run..].trim().is_empty()
    })
}

fn indented_at_most_three(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    (line.len() - trimmed.len() <= 3).then_some(trimmed)
}

/// The level and text of an ATX heading line, without its closing `#` sequence.
fn atx_heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = indented_at_most_three(line)?;
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    let rest = &trimmed[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let text = rest.trim();
    let without_closing = text.trim_end_matches('#');
    let text = if without_closing.is_empty() {
        ""
    } else if without_closing.ends_with([' ', '\t']) {
        without_closing.trim_end()
    } else {
        text
    };
    Some((level, text))
}

/// The outline: every heading of the shallowest levels that fit within the cap together, then
/// the first headings of the next level until the cap, so a long document keeps a map of its
/// whole length. Each section ends before the next heading of its level or a higher one.
fn outline(lines: &[&str], headings: &[Heading<'_>]) -> Vec<OutlineEntry> {
    let mut levels = headings
        .iter()
        .map(|heading| heading.level)
        .collect::<Vec<_>>();
    levels.sort_unstable();
    levels.dedup();
    let mut whole = 0;
    let mut partial = levels.first().copied();
    for level in &levels {
        let through = headings
            .iter()
            .filter(|heading| heading.level <= *level)
            .count();
        if through > OUTLINE_MAX_ENTRIES {
            partial = Some(*level);
            break;
        }
        whole = *level;
        partial = None;
    }
    let mut room = OUTLINE_MAX_ENTRIES
        - headings
            .iter()
            .filter(|heading| heading.level <= whole)
            .count();
    let mut entries = Vec::new();
    for (position, heading) in headings.iter().enumerate() {
        let listed = heading.level <= whole
            || (Some(heading.level) == partial && room > 0 && {
                room -= 1;
                true
            });
        if !listed {
            continue;
        }
        let end = headings[position + 1..]
            .iter()
            .find(|next| next.level <= heading.level)
            .map_or(lines.len(), |next| next.index);
        let (title, anchor) = plain_heading(heading.text);
        entries.push(OutlineEntry {
            line: heading.index + 1,
            end,
            chars: lines[heading.index..end]
                .iter()
                .map(|line| line.chars().count() + 1)
                .sum(),
            title,
            anchor,
        });
    }
    entries
}

/// A heading's text as plain text, and its in-page anchor: the fragment of the first link in it
/// that has one. A link that only marks the anchor, such as `[§](…#examples)`, leaves no text.
fn plain_heading(text: &str) -> (String, Option<String>) {
    let mut anchor = None;
    let title = plain_text(text, &mut |link_text, destination| {
        if anchor.is_none() {
            anchor = destination
                .split_once('#')
                .map(|(_, fragment)| fragment.to_owned())
                .filter(|fragment| !fragment.is_empty());
        }
        !ANCHOR_MARKS.contains(&link_text.trim())
    });
    (title, anchor)
}

/// Inline Markdown as plain text: links and images become their text, code spans their code,
/// and escapes, emphasis markers and runs of whitespace are folded away. `link` sees each link's
/// plain text and unescaped destination and says whether its text stays.
fn plain_text(text: &str, link: &mut dyn FnMut(&str, &str) -> bool) -> String {
    let characters = text.chars().collect::<Vec<_>>();
    let mut plain = String::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        match character {
            '\\' if characters
                .get(index + 1)
                .is_some_and(char::is_ascii_punctuation) =>
            {
                plain.push(characters[index + 1]);
                index += 2;
            }
            '`' => {
                let run = run_length(&characters, index, '`');
                if let Some(close) = find_run(&characters, index + run, '`', run) {
                    plain.extend(&characters[index + run..close]);
                    index = close + run;
                } else {
                    plain.extend(&characters[index..index + run]);
                    index += run;
                }
            }
            '!' if characters.get(index + 1) == Some(&'[') => {
                if let Some((label, destination, next)) = inline_link(&characters, index + 1) {
                    let label = plain_text(&label, link);
                    if link(&label, &destination) {
                        plain.push_str(&label);
                    }
                    index = next;
                } else {
                    plain.push(character);
                    index += 1;
                }
            }
            '[' => {
                if let Some((label, destination, next)) = inline_link(&characters, index) {
                    let label = plain_text(&label, link);
                    if link(&label, &destination) {
                        plain.push_str(&label);
                    }
                    index = next;
                } else {
                    plain.push(character);
                    index += 1;
                }
            }
            '*' | '_' => {
                let run = run_length(&characters, index, character);
                let before = index.checked_sub(1).map(|at| characters[at]);
                let after = characters.get(index + run).copied();
                let intraword = before.is_some_and(char::is_alphanumeric)
                    && after.is_some_and(char::is_alphanumeric);
                if intraword {
                    plain.extend(&characters[index..index + run]);
                }
                index += run;
            }
            _ => {
                plain.push(character);
                index += 1;
            }
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn run_length(characters: &[char], start: usize, marker: char) -> usize {
    characters[start..]
        .iter()
        .take_while(|c| **c == marker)
        .count()
}

/// The start of the next run of exactly `length` `marker`s from `start`.
fn find_run(characters: &[char], start: usize, marker: char, length: usize) -> Option<usize> {
    let mut index = start;
    while index < characters.len() {
        if characters[index] == marker {
            let run = run_length(characters, index, marker);
            if run == length {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

/// The inline link whose label opens at `open`: its label, its unescaped destination and the
/// index after it. Labels may nest brackets and hold escapes; the destination may carry a
/// quoted title, which is dropped.
fn inline_link(characters: &[char], open: usize) -> Option<(String, String, usize)> {
    let mut depth = 0;
    let mut index = open;
    let close = loop {
        match characters.get(index)? {
            '\\' => index += 1,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break index;
                }
            }
            _ => {}
        }
        index += 1;
    };
    if characters.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut destination = String::new();
    let mut index = close + 2;
    let mut parens = 0;
    let mut in_destination = true;
    loop {
        let character = *characters.get(index)?;
        match character {
            '\\' if characters
                .get(index + 1)
                .is_some_and(char::is_ascii_punctuation) =>
            {
                if in_destination {
                    destination.push(characters[index + 1]);
                }
                index += 1;
            }
            '(' => parens += 1,
            ')' if parens == 0 => break,
            ')' => parens -= 1,
            ' ' | '\t' if in_destination && !destination.is_empty() => in_destination = false,
            _ if in_destination && !character.is_whitespace() => destination.push(character),
            _ => {}
        }
        index += 1;
    }
    let label = characters[open + 1..close].iter().collect();
    let destination = destination
        .strip_prefix('<')
        .and_then(|inner| inner.strip_suffix('>'))
        .map_or(destination.clone(), str::to_owned);
    Some((label, destination, index + 1))
}

/// The lead: at most 200 characters of plain text from the first paragraph, after the lines
/// that hold only links at the start of the file. Headings, lists, quotes, tables, comments,
/// rules and code are not paragraphs.
fn lead(lines: &[&str]) -> Option<String> {
    let mut fence = None;
    let mut start = None;
    for (index, line) in lines.iter().enumerate() {
        if let Some(open) = fence {
            if closes_fence(line, open) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = opens_fence(line) {
            fence = Some(open);
        } else if !(line.trim().is_empty() || not_paragraph(line) || links_only(line)) {
            start = Some(index);
            break;
        }
    }
    let paragraph = lines[start?..]
        .iter()
        .take_while(|line| {
            !line.trim().is_empty() && !not_paragraph(line) && opens_fence(line).is_none()
        })
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let text = plain_text(&paragraph, &mut |_, _| true);
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= LEAD_MAX_CHARS {
        return Some(text);
    }
    let mut cut = text.chars().take(LEAD_MAX_CHARS - 1).collect::<String>();
    cut.push('…');
    Some(cut)
}

/// Whether a line opens or continues a block that is not a paragraph: a heading, a list item, a
/// quote, a table row, an HTML comment, a thematic break or indented code.
fn not_paragraph(line: &str) -> bool {
    if atx_heading(line).is_some() {
        return true;
    }
    let Some(trimmed) = indented_at_most_three(line) else {
        return true;
    };
    let ordered = trimmed
        .split_once(['.', ')'])
        .is_some_and(|(number, rest)| {
            !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
                && (rest.is_empty() || rest.starts_with(' '))
        });
    let rule = trimmed.chars().filter(|c| !c.is_whitespace()).count() >= 3
        && trimmed
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '-' | '*' | '_'));
    ordered
        || rule
        || ["- ", "* ", "+ ", ">", "|", "<!--"]
            .iter()
            .any(|marker| trimmed.starts_with(marker))
        || matches!(trimmed, "-" | "*" | "+")
}

/// Whether a line holds nothing but links, images and the punctuation between them.
fn links_only(line: &str) -> bool {
    let mut has_link = false;
    let rest = plain_text(line, &mut |_, _| {
        has_link = true;
        false
    });
    has_link && !rest.chars().any(char::is_alphanumeric)
}

/// `text` with a backslash before the `#` of each line outside fenced code that would be an
/// ATX heading, so it reads as text.
pub(super) fn escape_headings(text: &str) -> String {
    let lines = text.lines().collect::<Vec<_>>();
    let headings = headings(&lines);
    let mut escaped = String::with_capacity(text.len() + headings.len());
    let mut next = headings.iter().map(|heading| heading.index).peekable();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            escaped.push('\n');
        }
        if next.next_if_eq(&index).is_some() {
            let hashes = line.find('#').unwrap_or_default();
            escaped.push_str(&line[..hashes]);
            escaped.push('\\');
            escaped.push_str(&line[hashes..]);
        } else {
            escaped.push_str(line);
        }
    }
    escaped
}
