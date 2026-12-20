//! The product skill's size rules: how much each source file of the guide may hold in characters,
//! and how many rendered UTF-8 bytes a single unit (including the shared platform text prepended
//! to every platform topic, plus the trailing newline written to stdout) may produce. They never
//! read wording.

/// One source file of the guide, by its path from the guide's root with `/` between parts.
pub(crate) struct File {
    pub(crate) path: String,
    pub(crate) text: String,
}

/// The most characters the whole guide may hold.
const WHOLE_BUDGET: usize = 70_000;

/// The most UTF-8 bytes one rendered guide unit (`entry.md`, a non-platform topic, or
/// `platforms/shared.md` + `"\n\n"` + a platform topic, plus the trailing `\n`) may produce.
const SINGLE_RENDERED_BYTE_BUDGET: usize = 6_500;

const SHARED_PLATFORM_PATH: &str = "platforms/shared.md";

fn is_platform_topic(path: &str) -> bool {
    path.strip_prefix("platforms/")
        .is_some_and(|name| name != "shared.md")
}

/// The most characters a file may hold: the entry holds the most, platform topics leave room for
/// the shared platform text prepended at show time, and other topics sit in between.
fn budget(path: &str) -> usize {
    if path == "entry.md" {
        6_000
    } else if path == SHARED_PLATFORM_PATH {
        2_400
    } else if is_platform_topic(path) {
        4_500
    } else {
        4_000
    }
}

/// Each file over its budget, and the whole guide over its own, counted in characters.
pub(crate) fn budget_violations(files: &[File]) -> Vec<String> {
    let mut found = Vec::new();
    let mut whole = 0;
    for file in files {
        let characters = file.text.chars().count();
        whole += characters;
        let budget = budget(&file.path);
        if characters > budget {
            found.push(format!(
                "{}: {characters} characters, budget {budget}",
                file.path
            ));
        }
    }
    if whole > WHOLE_BUDGET {
        found.push(format!(
            "the whole guide: {whole} characters, budget {WHOLE_BUDGET}"
        ));
    }
    found
}

/// Each rendered guide unit over [`SINGLE_RENDERED_BYTE_BUDGET`] UTF-8 bytes, matching how
/// `forager skill show` trims each file, joins `platforms/shared.md` before a platform topic with
/// `"\n\n"`, and writes a trailing `"\n"` to stdout.
pub(crate) fn rendered_byte_violations(files: &[File]) -> Vec<String> {
    let shared = files
        .iter()
        .find(|file| file.path == SHARED_PLATFORM_PATH)
        .map(|file| file.text.trim_end());
    let mut found = Vec::new();
    for file in files {
        if file.path == SHARED_PLATFORM_PATH {
            continue;
        }
        let body = file.text.trim_end();
        let body_bytes = if is_platform_topic(&file.path) {
            shared.map_or(body.len(), |shared| shared.len() + 2 + body.len())
        } else {
            body.len()
        };
        let rendered_bytes = body_bytes + 1;
        if rendered_bytes > SINGLE_RENDERED_BYTE_BUDGET {
            found.push(format!(
                "{}: {rendered_bytes} rendered bytes, budget {SINGLE_RENDERED_BYTE_BUDGET}",
                file.path
            ));
        }
    }
    found
}
