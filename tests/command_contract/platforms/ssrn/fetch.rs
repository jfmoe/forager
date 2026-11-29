use std::process::Output;

use serde_json::json;

use crate::support::samples::sample;
use crate::support::{Fixture, Response, RunEnvironment, payload};

fn config(url: &str) -> String {
    format!("[providers.ssrn_crossref]\nurl = \"{url}\"\n")
}

fn fetch(environment: &RunEnvironment, arguments: &[&str]) -> Output {
    let mut command = vec!["platform", "ssrn", "fetch"];
    command.extend_from_slice(arguments);
    environment.run(&command)
}

/// Runs one fetch against a fixture that answers with `responses`, and returns the output and
/// the received requests.
fn run(arguments: &[&str], responses: Vec<Response>) -> (Output, Vec<String>) {
    let fixture = Fixture::start_sequence(responses);
    let environment = RunEnvironment::new(&config(&fixture.url));
    let output = fetch(&environment, arguments);
    (output, fixture.finish_all())
}

#[test]
fn a_fetch_prints_the_paper_it_names() {
    let (output, _) = run(
        &["ssrn:2042750"],
        vec![Response::json(200, &sample("ssrn_crossref/work.json"))],
    );
    let item = payload(&output);

    assert_eq!(
        (
            output.status.code(),
            [&item["platform"], &item["provider"], &item["ref"]],
        ),
        (
            Some(0),
            [
                &json!("ssrn"),
                &json!("ssrn_crossref"),
                &json!("ssrn:2042750")
            ],
        ),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
