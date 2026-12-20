//! The `forager skill` command group: printing the guide, and installing, checking and removing
//! the skill stub. The guide and the stub are in `ops/skill`; `show` prints text on success and
//! a JSON failure object when rejected, and the others print one JSON object.

use clap::Subcommand;

use super::dispatch::{AppError, CommandOutput};
use crate::skill::{self, InstallReport, Topic};
use crate::types::{ErrorKind, ErrorReport};

#[derive(Debug, Subcommand)]
pub(super) enum SkillCommand {
    /// Print the guide to using forager as Markdown: its entry, or the topics named, in order.
    ///
    /// Output is capped per call; request large topic sets in smaller batches.
    Show {
        /// Topics to print, such as `direct-retrieval` or `platforms/hn`.
        #[arg(value_parser = parse_topic, conflicts_with = "list")]
        topics: Vec<Topic>,
        /// Print the topic names, one per line.
        #[arg(long)]
        list: bool,
    },
    /// Install the skill stub into Claude Code's skill directory and the shared agents one.
    Setup {
        /// Replace a skill named forager that forager did not install, or a newer stub.
        #[arg(long)]
        force: bool,
    },
    /// Report whether each skill directory holds the stub this forager carries.
    Status,
    /// Remove the skill stub that setup installed, and nothing else.
    Remove,
}

fn parse_topic(value: &str) -> Result<Topic, String> {
    Topic::parse(value).ok_or_else(|| {
        format!(
            "unknown topic `{value}`; expected one of: {}",
            topic_names().join(", ")
        )
    })
}

fn topic_names() -> Vec<String> {
    Topic::all().map(Topic::name).collect()
}

pub(super) fn run(command: SkillCommand) -> Result<CommandOutput, AppError> {
    let targets = || {
        skill::targets(|name| std::env::var_os(name))
            .map_err(|error| AppError::SkillDirectories(error.to_string()))
    };
    match command {
        SkillCommand::Show { list: true, .. } => Ok(CommandOutput::Text(topic_names().join("\n"))),
        SkillCommand::Show { topics, .. } => match skill::show(&topics) {
            Ok(text) => Ok(CommandOutput::Text(text)),
            Err(error) => Ok(CommandOutput::failed(
                ErrorReport::new(ErrorKind::Argument, &error.to_string()).with_hint(error.hint()),
            )),
        },
        SkillCommand::Setup { force } => finish(&skill::setup(&targets()?, force)),
        SkillCommand::Status => finish(&skill::status(&targets()?)),
        SkillCommand::Remove => finish(&skill::remove(&targets()?)),
    }
}

/// The report, failed when a target could not be changed. Like a configuration file that cannot
/// be written, a skill directory that cannot is the user's to repair, so it is a configuration
/// failure.
fn finish(report: &InstallReport) -> Result<CommandOutput, AppError> {
    Ok(CommandOutput::Report {
        fields: serde_json::to_value(report)
            .map_err(|error| AppError::Runtime(error.to_string()))?,
        warnings: report.warnings.clone(),
        failure: (report.failures() > 0).then(|| {
            ErrorReport::new(
                ErrorKind::Config,
                "a skill directory could not be changed; see `targets`",
            )
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::skill::{Action, Agent, State, TargetReport};

    #[test]
    fn a_skill_directory_that_cannot_be_changed_is_a_configuration_failure() {
        let report = InstallReport {
            stub_version: 1,
            targets: vec![TargetReport {
                agent: Agent::Agents,
                path: PathBuf::from("/skills/forager"),
                state: State::Missing,
                version: None,
                action: Some(Action::Failed),
                error: Some("permission denied".to_owned()),
            }],
            warnings: Vec::new(),
        };

        let Ok(CommandOutput::Report { failure, .. }) = finish(&report) else {
            panic!("a report");
        };

        assert_eq!(
            failure.map(|failure| failure.exit_code()),
            Some(ErrorKind::Config.exit_code())
        );
    }

    #[test]
    fn a_skill_show_over_the_output_cap_is_an_argument_failure_with_split_batches() {
        let output = run(SkillCommand::Show {
            topics: Topic::all().collect(),
            list: false,
        })
        .expect("over-cap show returns a failure report");

        let CommandOutput::Report {
            failure: Some(failure),
            ..
        } = output
        else {
            panic!("expected a failure report, got {output:?}");
        };
        let report = serde_json::to_value(&failure).expect("serialize error report");
        let hint = report["hint"].as_str().unwrap_or_default();

        assert_eq!(
            (
                failure.exit_code(),
                report["code"].as_str(),
                hint.starts_with("run smaller batches: `forager skill show "),
                hint.contains("` then `forager skill show "),
            ),
            (
                ErrorKind::Argument.exit_code(),
                Some("argument"),
                true,
                true
            ),
            "report: {report}"
        );
    }
}
