use crate::support::polymarket::{config, run};
use crate::support::polymarket_api_samples::resolved;
use crate::support::{Fixture, RunEnvironment, ok_json, payload, stderr};

#[test]
fn an_abstract_fetch_prints_the_resolution_rules() {
    let slug = "will-donald-trump-win-the-2024-us-presidential-election";
    let gamma = Fixture::start_sequence(vec![ok_json(&resolved(slug, "Donald Trump", true))]);
    let clob = Fixture::start_sequence(Vec::new());
    let environment = RunEnvironment::new(&config(&gamma.url, &clob.url));

    let output = run(
        &environment,
        &[
            "fetch",
            &format!("polymarket:market/{slug}"),
            "--depth",
            "abstract",
        ],
    );
    gamma.finish();
    clob.finish_all();
    let payload = payload(&output);

    assert_eq!(
        (
            output.status.code(),
            &payload["ok"],
            payload["rules"].as_str()
        ),
        (Some(0), &serde_json::json!(true), Some("Event rules.")),
        "stderr: {}",
        stderr(&output)
    );
}
