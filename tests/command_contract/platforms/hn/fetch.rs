use std::fs;
use std::path::Path;
use std::process::Output;

use serde_json::json;

use crate::support::hn::config;
use crate::support::samples::sample;
use crate::support::{Fixture, Response, RunEnvironment, payload, stderr};

fn fetch(environment: &RunEnvironment, arguments: &[&str]) -> Output {
    let mut command = vec!["platform", "hn", "fetch"];
    command.extend_from_slice(arguments);
    environment.run(&command)
}

#[test]
fn a_thread_is_written_to_the_out_dir_and_reported_as_its_document() {
    let algolia =
        Fixture::start_sequence(vec![Response::json(200, &sample("hn_api/item-tree.json"))]);
    let firebase = Fixture::start_sequence(vec![Response::json(
        200,
        &sample("hn_api/firebase-item.json"),
    )]);
    let environment = RunEnvironment::new(&config(&algolia.url, &firebase.url));
    let out_dir = tempfile::tempdir().expect("out directory");

    let output = fetch(
        &environment,
        &[
            "https://news.ycombinator.com/item?id=8863&p=2",
            "--out-dir",
            out_dir.path().to_str().expect("UTF-8 path"),
        ],
    );
    algolia.finish_all();
    firebase.finish_all();
    let payload = payload(&output);
    let path = Path::new(payload["doc"]["path"].as_str().expect("a delivered file"));
    let written = fs::read_to_string(path).expect("read discussion file");

    assert_eq!(
        (
            output.status.code(),
            [&payload["platform"], &payload["provider"], &payload["ref"]],
            [payload.get("content_url"), payload.get("content_provider")],
            path.parent(),
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("hn-8863-")),
            &payload["doc"]["chars"],
            &payload["doc"]["outline"][1]["title"],
        ),
        (
            Some(0),
            [&json!("hn"), &json!("hn_api"), &json!("hn:8863")],
            [None, None],
            Some(out_dir.path()),
            true,
            &json!(written.chars().count()),
            &json!("Comments"),
        ),
        "stderr: {}",
        stderr(&output)
    );
}
