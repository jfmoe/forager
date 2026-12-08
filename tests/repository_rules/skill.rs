//! The product skill's size rule: how much each source file of the guide may hold. It counts
//! characters, never reads wording.

/// One source file of the guide, by its path from the guide's root with `/` between parts.
pub(crate) struct File {
    pub(crate) path: String,
    pub(crate) text: String,
}

/// The most characters the whole guide may hold.
const WHOLE_BUDGET: usize = 70_000;

/// The most characters a file may hold: the entry and each platform's topic carry more than a
/// branch, diagnostics or feedback topic or the text every platform shares.
fn budget(path: &str) -> usize {
    let platform_topic = path
        .strip_prefix("platforms/")
        .is_some_and(|name| name != "shared.md");
    if path == "entry.md" || platform_topic {
        6_000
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
