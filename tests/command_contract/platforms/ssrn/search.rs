use std::process::Output;

use serde_json::json;

use crate::support::samples::sample;
use crate::support::{Fixture, Response, RunEnvironment, payload, refs, stderr};

fn config(url: &str) -> String {
    format!("[providers.ssrn_crossref]\nurl = \"{url}\"\n")
}

fn search(environment: &RunEnvironment, arguments: &[&str]) -> Output {
    let mut command = vec!["platform", "ssrn", "search"];
    command.extend_from_slice(arguments);
    environment.run(&command)
}

/// Runs one page in its own environment and returns the output and the received request.
fn page(arguments: &[&str], response: Response) -> (Output, String) {
    let fixture = Fixture::start_sequence(vec![response]);
    let environment = RunEnvironment::new(&config(&fixture.url));
    let output = search(&environment, arguments);
    (output, fixture.finish())
}

#[test]
fn a_search_prints_the_ssrn_papers_and_warns_of_the_skipped_dois() {
    let (output, _) = page(
        &["momentum"],
        Response::json(200, &sample("ssrn_crossref/work-list.json")),
    );

    let page = payload(&output);

    assert_eq!(
        (
            output.status.code(),
            &page["platform"],
            &page["provider"],
            refs(&page),
            page["warnings"]
                .as_array()
                .is_some_and(|warnings| warnings.iter().any(|warning| warning
                    .as_str()
                    .is_some_and(|warning| warning.contains("10.1016/j.jfineco.2020.01.001")))),
        ),
        (
            Some(0),
            &json!("ssrn"),
            &json!("ssrn_crossref"),
            vec!["ssrn:1".to_owned(), "ssrn:2".to_owned()],
            true,
        ),
        "stderr: {}",
        stderr(&output)
    );
}
