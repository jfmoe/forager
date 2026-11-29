use serde_json::{Value, json};

use crate::support::{RunEnvironment, record_files, stderr};

#[test]
fn a_configuration_failure_is_one_stdout_object_that_exits_three_without_a_journal() {
    let invalid_config = RunEnvironment::new("invalid = [");

    for arguments in [
        &["search", "query", "--capabilities", "none"][..],
        &["fetch", "https://example.test"],
    ] {
        let output = invalid_config.run(arguments);
        let payload: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{arguments:?} did not return JSON: {error}; stdout: {}; stderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });

        assert_eq!(
            (
                output.status.code(),
                &payload["ok"],
                &payload["error"]["code"],
                &payload["error"]["exit_code"],
                payload.get("journal_ref"),
                payload.get("journal_status"),
                stderr(&output),
            ),
            (
                Some(3),
                &json!(false),
                &json!("config"),
                &json!(3),
                None,
                None,
                String::new(),
            ),
            "arguments: {arguments:?}"
        );
        assert!(
            payload["error"]["message"]
                .as_str()
                .is_some_and(|message| !message.is_empty() && message.chars().count() <= 500),
            "arguments: {arguments:?}; payload: {payload}"
        );
        assert!(
            !invalid_config.state_dir.join("forager/journal").exists(),
            "arguments: {arguments:?} created a default journal"
        );
    }
}

#[test]
fn a_cross_field_argument_failure_is_one_stdout_object_that_exits_two() {
    let output = RunEnvironment::new("").run(&[
        "platform",
        "polymarket",
        "history",
        "polymarket:market/fed-decision",
        "--from",
        "2026-10-23",
        "--to",
        "2026-10-22",
    ]);
    let payload: Value = serde_json::from_slice(&output.stdout).expect("parse JSON stdout");

    assert_eq!(
        (
            output.status.code(),
            &payload["error"]["code"],
            &payload["error"]["exit_code"],
            stderr(&output),
        ),
        (Some(2), &json!("argument"), &json!(2), String::new()),
        "{payload}"
    );
}

#[test]
fn recordable_search_preflight_failure_is_journaled_once() {
    let environment = RunEnvironment::new("");

    let output = environment.run(&["search", "query", "--capabilities", "none"]);
    let payload: Value = serde_json::from_slice(&output.stdout).expect("parse JSON stdout");
    let journal_ref = payload["journal_ref"].as_str().expect("journal reference");
    let journal: Value =
        serde_json::from_slice(&std::fs::read(journal_ref).expect("read preflight journal record"))
            .expect("parse preflight journal record");
    let journal_dir = environment.state_dir.join("forager/journal");

    assert_eq!(
        (
            output.status.code(),
            &payload["error"]["code"],
            payload.get("journal_status"),
            record_files(&journal_dir).len(),
            &journal["result"]["status"],
            &journal["result"]["error_kind"],
            &journal["result"]["query"],
            journal["execution"]["provider_attempts"]
                .as_array()
                .map(Vec::len),
            &journal["execution"]["plan_summary"],
        ),
        (
            Some(3),
            &json!("config"),
            None,
            1,
            &json!("error"),
            &json!("config"),
            &json!("query"),
            Some(0),
            &json!({"source": "preflight", "capabilities": []}),
        )
    );
    assert_eq!(stderr(&output), "");
}
