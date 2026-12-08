//! The `skill` commands through the binary: `show` prints the guide as text, and setup, status
//! and remove reach the skill directories under the home the binary runs with. What each writes
//! and reports is decided in the crate.

use std::process::Output;

use serde_json::{Value, json};

use crate::support::{RunEnvironment, payload, stderr};

/// An environment whose configuration file cannot be parsed, so a command that read it would
/// fail.
fn unparsable_configuration() -> RunEnvironment {
    RunEnvironment::new("this is [not toml")
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn skill_show_prints_the_guide_as_text_without_configuration_or_telemetry() {
    let environment = unparsable_configuration();

    let entry = environment.run(&["skill", "show"]);
    let topic = environment.run(&["skill", "show", "platforms/hn"]);
    let list = environment.run(&["skill", "show", "--list"]);

    assert_eq!(
        (
            [&entry, &topic, &list].map(|output| output.status.code()),
            text(&entry).starts_with("# forager\n"),
            serde_json::from_slice::<Value>(&entry.stdout).is_err(),
            text(&topic).contains("# Hacker News"),
            text(&list).lines().any(|line| line == "platforms/hn"),
            [&entry, &topic, &list].map(|output| output.stderr.is_empty()),
            environment.state_dir.exists(),
        ),
        ([Some(0); 3], true, true, true, true, [true; 3], false),
        "stderr: {}",
        stderr(&entry)
    );
}

#[test]
fn setup_status_and_remove_manage_the_stub_in_the_home_skill_directories() {
    let environment = unparsable_configuration();
    let installed = [".claude/skills/forager", ".agents/skills/forager"]
        .map(|path| environment.home().join(path).join("SKILL.md"));

    let setup = environment.run(&["skill", "setup"]);
    let written = installed.each_ref().map(|path| path.is_file());
    let status = environment.run(&["skill", "status"]);
    let remove = environment.run(&["skill", "remove"]);
    let outcomes = |output: &Output| {
        payload(output)["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .map(|target| {
                (
                    target["agent"].clone(),
                    target["state"].clone(),
                    target["action"].clone(),
                )
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(
        (
            [&setup, &status, &remove].map(|output| output.status.code()),
            outcomes(&setup),
            written,
            outcomes(&status),
            outcomes(&remove),
            installed.each_ref().map(|path| path.exists()),
            environment.state_dir.exists(),
        ),
        (
            [Some(0); 3],
            vec![
                (json!("claude_code"), json!("missing"), json!("installed")),
                (json!("agents"), json!("missing"), json!("installed")),
            ],
            [true; 2],
            vec![
                (json!("claude_code"), json!("current"), Value::Null),
                (json!("agents"), json!("current"), Value::Null),
            ],
            vec![
                (json!("claude_code"), json!("current"), json!("removed")),
                (json!("agents"), json!("current"), json!("removed")),
            ],
            [false; 2],
            false,
        ),
        "setup stderr: {}",
        stderr(&setup)
    );
}
