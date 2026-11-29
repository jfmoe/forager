//! `forager platform x fetch` against a local xAI Responses fixture that replays the stored
//! thread response.

use crate::support::main_search_samples::completed;
use crate::support::samples::sample_json;
use crate::support::x::config;
use serde_json::json;

use crate::support::{Fixture, RunEnvironment, payload};

const KEY: &str = "test-xai-key-a";
const ROOT: &str = "x:2110126570233094527";

#[test]
fn a_fetch_prints_the_post_with_its_thread() {
    let fixture = Fixture::start_sequence(vec![completed(&sample_json("xai/x-thread.json"))]);
    let environment = RunEnvironment::new(&config(&fixture.url, &[KEY]));

    let output = environment.run(&["platform", "x", "fetch", ROOT]);
    fixture.finish_all();
    let payload = payload(&output);
    let thread = payload["thread"].as_array().cloned().unwrap_or_default();

    assert_eq!(
        (
            output.status.code(),
            &payload["ok"],
            &thread[0]["ref"],
            &thread[0]["author_handle"],
            &thread[0]["role"],
            thread
                .iter()
                .any(|post| post["author_handle"] == "example_fan3"
                    && post["role"] == "reply"
                    && post["text"] == "Nice!"),
        ),
        (
            Some(0),
            &json!(true),
            &json!(ROOT),
            &json!("SpaceX"),
            &json!("root"),
            true,
        ),
        "{payload}"
    );
}
