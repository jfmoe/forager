use std::ffi::OsString;
use std::io;
use std::process::ExitCode;

use clap::error::ErrorKind as ParseErrorKind;
use clap::{CommandFactory, Parser};
use forager::app::{
    self, Cli, CommandKind, CommandOutput, Invocation, Presentation, ProviderError, SearchFailure,
    provider_failure,
};
use forager::types::{
    ErrorKind, ErrorReport, JournalOutcome, ProviderAttempt, SearchCandidate, SearchOutcome,
};
use serde::Serialize;
use serde_json::{Map, Value};

/// The size a default failure payload stays within, so a caller can read it whole.
const FAILURE_PAYLOAD_TARGET_BYTES: usize = 4096;

fn main() -> ExitCode {
    let cli = match parse(std::env::args_os()) {
        Parsed::Run(cli) => cli,
        Parsed::Text(text) => return ExitCode::from(Rendered::text(text).emit()),
        Parsed::Failure(report) => {
            return ExitCode::from(Rendered::failure(&report, Map::new(), Vec::new()).emit());
        }
    };
    let command = cli.kind();
    let (rendered, invocation) = match app::run(cli) {
        Ok(output) => {
            let invocation = output.invocation();
            (render(output), invocation)
        }
        Err(error) => (
            Rendered::failure(&error.report(), Map::new(), Vec::new()),
            error.invocation(),
        ),
    };
    let exit_code = rendered.emit();
    finish(command, invocation, exit_code)
}

/// What the command line asks for: a command to run, the help or version text, or the
/// argument failure that ends it before anything runs.
#[derive(Debug)]
enum Parsed {
    Run(Cli),
    Text(String),
    Failure(ErrorReport),
}

fn parse<I, T>(arguments: I) -> Parsed
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let arguments = arguments.into_iter().map(Into::into).collect::<Vec<_>>();
    match Cli::try_parse_from(&arguments) {
        Ok(cli) => Parsed::Run(cli),
        Err(error) => match error.kind() {
            ParseErrorKind::DisplayHelp | ParseErrorKind::DisplayVersion => {
                Parsed::Text(error.to_string())
            }
            _ => Parsed::Failure(argument_failure(&error, &reached_command(&arguments))),
        },
    }
}

/// The argument failure of a command line the parser refused in `command`. Its message is the
/// parser's error without its usage and tips, and its hint the parser's suggestion of a similar
/// name, or the help of `command`.
fn argument_failure(error: &clap::Error, command: &str) -> ErrorReport {
    if matches!(
        error.kind(),
        ParseErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            | ParseErrorKind::MissingSubcommand
    ) {
        return ErrorReport::new(
            ErrorKind::Argument,
            &format!("`{command}` needs a subcommand"),
        )
        .with_hint(format!("run `{command} --help` to list its subcommands"));
    }
    let rendered = error.to_string();
    let lines = rendered.lines().map(str::trim).take_while(|line| {
        !line.starts_with("Usage:") && !line.starts_with("For more information")
    });
    let message = lines
        .clone()
        .filter(|line| !line.is_empty() && !line.starts_with("tip: "))
        .collect::<Vec<_>>()
        .join(" ");
    let message = message.strip_prefix("error: ").unwrap_or(&message);
    // The parser's tip helps only when it names a similar argument or value; its other tips
    // are about shell quoting.
    let hint = lines
        .filter_map(|line| line.strip_prefix("tip: "))
        .find(|tip| tip.contains("similar"))
        .map_or_else(
            || format!("run `{command} --help` for its arguments"),
            str::to_owned,
        );
    ErrorReport::new(ErrorKind::Argument, message).with_hint(hint)
}

/// The deepest command `arguments` name, such as `forager platform youtube`: the program and
/// each leading word that names a subcommand of the one before it, skipping options.
fn reached_command(arguments: &[OsString]) -> String {
    let mut command = Cli::command();
    let mut path = vec![command.get_name().to_owned()];
    for word in arguments.iter().skip(1).filter_map(|word| word.to_str()) {
        if word.starts_with('-') {
            continue;
        }
        let Some(subcommand) = command.find_subcommand(word).cloned() else {
            break;
        };
        path.push(subcommand.get_name().to_owned());
        command = subcommand;
    }
    path.join(" ")
}

/// The terminal function: every command passes through it once its exit code is settled. Its
/// kind alone decides whether it writes a telemetry record.
fn finish(command: CommandKind, invocation: Invocation, exit_code: u8) -> ExitCode {
    match command {
        CommandKind::Retrieval(command) => app::record_invocation(command, invocation, exit_code),
        CommandKind::Config
        | CommandKind::Doctor
        | CommandKind::Setup
        | CommandKind::Browser
        | CommandKind::Skill => {}
    }
    ExitCode::from(exit_code)
}

/// What a command prints: its stdout, the attempt log on stderr when `log.level` asks for it, and
/// the exit code.
#[derive(Debug)]
struct Rendered {
    stdout: Stdout,
    stderr: Option<String>,
    exit_code: u8,
}

/// What a command prints on stdout: one JSON object, or the text of help, version and the other
/// commands whose output is text.
#[derive(Debug)]
enum Stdout {
    Json(Value),
    Text(String),
}

impl Rendered {
    fn text(text: String) -> Self {
        Self {
            stdout: Stdout::Text(text),
            stderr: None,
            exit_code: 0,
        }
    }

    fn success(fields: Value, warnings: Vec<String>) -> Self {
        Self {
            stdout: Stdout::Json(envelope(fields, None, warnings)),
            stderr: None,
            exit_code: 0,
        }
    }

    fn failure(report: &ErrorReport, fields: Map<String, Value>, warnings: Vec<String>) -> Self {
        Self {
            stdout: Stdout::Json(envelope(Value::Object(fields), Some(report), warnings)),
            stderr: None,
            exit_code: report.exit_code(),
        }
    }

    /// The failure of a result that could not be turned into JSON.
    fn unrenderable(error: &serde_json::Error) -> Self {
        Self::failure(
            &ErrorReport::new(
                ErrorKind::Runtime,
                &format!("cannot render the result: {error}"),
            ),
            Map::new(),
            Vec::new(),
        )
    }

    fn with_attempt_log(self, attempt_log: Option<String>) -> Self {
        Self {
            stderr: attempt_log,
            ..self
        }
    }

    fn emit(self) -> u8 {
        match &self.stdout {
            Stdout::Json(object) => write_line(io::stdout().lock(), &object.to_string()),
            Stdout::Text(text) => write_line(io::stdout().lock(), text.trim_end()),
        }
        if let Some(log) = self.stderr {
            write_line(io::stderr().lock(), &log);
        }
        self.exit_code
    }
}

/// The one object a command prints: `ok`, then the command's `fields`, then `error` when it
/// failed and `warnings` when it degraded. A field without a value is left out at every depth,
/// while empty collections and false booleans stay.
fn envelope(fields: Value, error: Option<&ErrorReport>, warnings: Vec<String>) -> Value {
    let mut object = match fields {
        Value::Object(object) => object,
        Value::Null => Map::new(),
        other => Map::from_iter([("result".to_owned(), other)]),
    };
    object.insert("ok".into(), Value::Bool(error.is_none()));
    if let Some(error) = error {
        object.insert(
            "error".into(),
            serde_json::to_value(error).expect("an error report serializes"),
        );
    }
    if !warnings.is_empty() {
        object.insert("warnings".into(), warnings.into());
    }
    without_nulls(Value::Object(object))
}

fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key, without_nulls(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(without_nulls).collect()),
        other => other,
    }
}

/// The warnings a diagnostic carries, one per line.
fn warnings(diagnostic: Option<&str>) -> Vec<String> {
    diagnostic
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

// Rendering stays explicit so each command output remains visible in one exhaustive match.
#[expect(clippy::too_many_lines)]
fn render(output: CommandOutput) -> Rendered {
    match output {
        CommandOutput::Text(text) => Rendered::text(text),
        CommandOutput::Report {
            fields,
            warnings,
            failure,
        } => match failure {
            None => Rendered::success(fields, warnings),
            Some(report) => Rendered::failure(
                &report,
                match fields {
                    Value::Object(object) => object,
                    _ => Map::new(),
                },
                warnings,
            ),
        },
        CommandOutput::SearchPreflight { error, journal } => Rendered::failure(
            &error.report(),
            journal_fields(&journal),
            journal_warning(&journal).into_iter().collect(),
        ),
        CommandOutput::Search {
            result,
            journal,
            presentation,
        } => render_search(result, &journal, presentation),
        CommandOutput::Exa {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |outcome| &outcome.attempts,
            |outcome| outcome.diagnostic,
        ),
        CommandOutput::Fetch {
            result,
            host: _,
            presentation,
        } => render_result(
            result,
            presentation,
            |outcome| &outcome.attempts,
            |outcome| outcome.diagnostic,
        ),
        CommandOutput::Map {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |outcome| &outcome.attempts,
            |outcome| outcome.diagnostic,
        ),
        CommandOutput::PlatformSearch {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |page| &page.attempts,
            |page| page.diagnostic,
        ),
        CommandOutput::PlatformFetch {
            result,
            presentation,
        } => render_result(
            *result,
            presentation,
            |fetched| &fetched.attempts,
            |fetched| fetched.diagnostic,
        ),
        CommandOutput::PlatformComments {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |page| page.attempts(),
            forager::types::PlatformCommentsPage::into_diagnostic,
        ),
        CommandOutput::PlatformAsk {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |answer| answer.attempts(),
            forager::types::PlatformAskResult::into_diagnostic,
        ),
        CommandOutput::PlatformTranscribe {
            result,
            presentation,
        } => render_result(
            *result,
            presentation,
            |transcribed| &transcribed.fetched.attempts,
            |transcribed| transcribed.fetched.diagnostic,
        ),
        CommandOutput::HnStories {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |listing| &listing.attempts,
            |listing| listing.diagnostic,
        ),
        CommandOutput::PolymarketHistory {
            result,
            presentation,
        } => render_result(
            result,
            presentation,
            |history| &history.attempts,
            |history| history.diagnostic,
        ),
    }
}

/// Renders a retrieval result: a success with the fields of its value, or the failure object of
/// its provider failure; `--verbose` adds every provider attempt to either.
fn render_result<T: Serialize>(
    result: Result<T, ProviderError>,
    presentation: Presentation,
    attempts: impl Fn(&T) -> &[ProviderAttempt],
    diagnostic: impl FnOnce(T) -> Option<String>,
) -> Rendered {
    let Presentation {
        verbose,
        attempt_log,
    } = presentation;
    let rendered = match result {
        Ok(value) => match result_fields(&value, attempts(&value), verbose) {
            Ok(fields) => Rendered::success(fields, warnings(diagnostic(value).as_deref())),
            Err(error) => Rendered::unrenderable(&error),
        },
        Err(error) => match failure_fields(&error, verbose) {
            Ok(fields) => Rendered::failure(
                &provider_failure(&error),
                fields,
                warnings(error.diagnostic.as_deref()),
            ),
            Err(error) => Rendered::unrenderable(&error),
        },
    };
    rendered.with_attempt_log(attempt_log)
}

/// The fields of a successful `result`, followed by its `attempts` as `provider_attempts` when
/// `verbose`.
fn result_fields<T: Serialize>(
    result: &T,
    attempts: &[ProviderAttempt],
    verbose: bool,
) -> Result<Value, serde_json::Error> {
    let mut fields = serde_json::to_value(result)?;
    if verbose && let Value::Object(object) = &mut fields {
        object.insert("provider_attempts".into(), serde_json::to_value(attempts)?);
    }
    Ok(fields)
}

/// The fields beside the `error` of a provider failure: its attempts, when `verbose`.
fn failure_fields(
    error: &ProviderError,
    verbose: bool,
) -> Result<Map<String, Value>, serde_json::Error> {
    let mut fields = Map::new();
    if verbose {
        fields.insert(
            "provider_attempts".into(),
            serde_json::to_value(&error.attempts)?,
        );
    }
    Ok(fields)
}

/// The journal fields a search carries: its record's reference, and the journal's status only
/// when the record could not be written.
fn journal_fields(journal: &JournalOutcome) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(reference) = &journal.reference {
        fields.insert("journal_ref".into(), reference.clone().into());
    }
    if journal.status == "failed" {
        fields.insert("journal_status".into(), journal.status.into());
    }
    fields
}

fn journal_warning(journal: &JournalOutcome) -> Option<String> {
    journal
        .warning
        .as_ref()
        .map(|warning| format!("Search Result Journal warning: {warning}"))
}

fn render_search(
    result: Result<SearchOutcome, Box<SearchFailure>>,
    journal: &JournalOutcome,
    presentation: Presentation,
) -> Rendered {
    let Presentation {
        verbose,
        attempt_log,
    } = presentation;
    let rendered = match result {
        Ok(outcome) => match result_fields(&outcome, &outcome.attempts, verbose) {
            Ok(Value::Object(mut fields)) => {
                fields.extend(journal_fields(journal));
                let mut warnings = warnings(outcome.diagnostic.as_deref());
                warnings.extend(journal_warning(journal));
                Rendered::success(Value::Object(fields), warnings)
            }
            Ok(_) => Rendered::success(Value::Null, Vec::new()),
            Err(error) => Rendered::unrenderable(&error),
        },
        Err(failure) => match render_search_failure(&failure, journal, verbose) {
            Ok(rendered) => rendered,
            Err(error) => Rendered::unrenderable(&error),
        },
    };
    rendered.with_attempt_log(attempt_log)
}

/// A failed search keeps the capability gaps and the Search Candidates it gathered. Without
/// `--verbose` the candidates lose their summaries and keep only as many as fit the failure
/// payload's target; the journal keeps every one.
fn render_search_failure(
    failure: &SearchFailure,
    journal: &JournalOutcome,
    verbose: bool,
) -> Result<Rendered, serde_json::Error> {
    let report = provider_failure(&failure.error);
    let mut warnings = warnings(failure.error.diagnostic.as_deref());
    warnings.extend(journal_warning(journal));
    let mut fields = failure_fields(&failure.error, verbose)?;
    fields.extend(journal_fields(journal));
    if !failure.capability_gaps.is_empty() {
        fields.insert(
            "capability_gaps".into(),
            serde_json::to_value(&failure.capability_gaps)?,
        );
    }
    if !failure.extra_sources.is_empty() {
        if verbose {
            fields.insert(
                "extra_sources".into(),
                serde_json::to_value(&failure.extra_sources)?,
            );
        } else {
            fields.insert("extra_sources".into(), Value::Array(Vec::new()));
            fields.insert("extra_sources_truncated".into(), Value::Bool(false));
            let base_len = envelope(
                Value::Object(fields.clone()),
                Some(&report),
                warnings.clone(),
            )
            .to_string()
            .len();
            let (kept, truncated) =
                fit_failure_candidates(base_len, summaryless(&failure.extra_sources)?);
            fields.insert("extra_sources".into(), Value::Array(kept));
            fields.insert("extra_sources_truncated".into(), Value::Bool(truncated));
        }
    }
    Ok(Rendered::failure(&report, fields, warnings))
}

fn summaryless(candidates: &[SearchCandidate]) -> Result<Vec<Value>, serde_json::Error> {
    let Value::Array(mut candidates) = serde_json::to_value(candidates)? else {
        return Ok(Vec::new());
    };
    for candidate in &mut candidates {
        if let Some(fields) = candidate.as_object_mut() {
            fields.remove("summary");
        }
    }
    Ok(candidates)
}

// Callers read the default failure payload in full, so its 4 KiB target outranks candidate
// completeness; the journal keeps every candidate.
fn fit_failure_candidates(base_len: usize, candidates: Vec<Value>) -> (Vec<Value>, bool) {
    let total = candidates.len();
    let mut encoded_len = base_len;
    let mut kept = Vec::new();
    for candidate in candidates {
        let separator_len = usize::from(!kept.is_empty());
        let candidate_len = without_nulls(candidate.clone()).to_string().len();
        if encoded_len + separator_len + candidate_len > FAILURE_PAYLOAD_TARGET_BYTES {
            break;
        }
        encoded_len += separator_len + candidate_len;
        kept.push(candidate);
    }
    let truncated = kept.len() < total;
    (kept, truncated)
}

/// Writes `text` and a line break to `stream`, as `println!` would. A reader that closed the pipe
/// early, as `forager … | head` does, wants no more output, so that write is dropped instead of
/// panicking: the command keeps its settled exit code and still reaches the terminal function.
fn write_line(mut stream: impl io::Write, text: &str) {
    if let Err(error) = writeln!(stream, "{text}").and_then(|()| stream.flush()) {
        assert!(
            error.kind() == io::ErrorKind::BrokenPipe,
            "failed printing a command's output: {error}"
        );
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
