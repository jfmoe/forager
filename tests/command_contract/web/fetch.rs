use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::support::samples::sample_json;
use crate::support::web_samples::jina;
use crate::support::{Fixture, Response, RunEnvironment, object_keys, payload};

/// The stored Tavily extract answer whose page content is `raw_content`.
fn tavily_extract(raw_content: &str) -> String {
    let mut answer = sample_json("tavily/extract.json");
    answer["results"][0]["raw_content"] = serde_json::json!(raw_content);
    answer.to_string()
}

/// The stored Jina Reader error with `message` as its reason.
fn jina_refusal(message: &str) -> String {
    let mut answer = sample_json("jina/error.json");
    answer["message"] = serde_json::json!(message);
    answer["readableMessage"] = serde_json::json!(message);
    answer.to_string()
}

#[test]
fn fetch_reports_thin_content_when_every_configured_provider_is_thin() {
    let jina = Fixture::start_sequence(vec![jina("thin")]);
    let tavily = Fixture::start(200, "application/json", &tavily_extract("also thin"));
    let config = fetch_config(
        &jina.url,
        &["jina-key"],
        &tavily.url,
        &["tavily-key"],
        "http://127.0.0.1:9",
        &[],
        &["jina", "tavily", "firecrawl"],
    );
    let environment = RunEnvironment::new(&config);

    let output = environment.run(&["fetch", "https://example.test/article", "--verbose"]);
    let payload: Value = serde_json::from_slice(&output.stdout).expect("parse JSON stdout");

    assert_eq!(
        (
            output.status.code(),
            &payload["error"]["code"],
            payload["provider_attempts"].as_array().map(Vec::len),
            payload["provider_attempts"]
                .as_array()
                .is_some_and(|attempts| attempts.iter().all(|attempt| {
                    attempt["error_kind"] == Value::String("thin_content".into())
                })),
        ),
        (
            Some(5),
            &Value::String("thin_content".into()),
            Some(2),
            true,
        )
    );
    jina.finish();
    tavily.finish();
}

#[test]
fn an_upstream_failure_prints_one_failure_object_without_any_protected_value() {
    let canary = "fetch-canary-do-not-print";
    let refusal = || {
        Response::new(
            401,
            "application/json",
            &jina_refusal(&format!("bad credential {canary}")),
        )
    };
    // Jina's anonymous fallback follows its rejected key.
    let jina = Fixture::start_sequence(vec![refusal(), refusal()]);
    let config = fetch_config(
        &jina.url,
        &[canary],
        "http://127.0.0.1:9",
        &[],
        "http://127.0.0.1:9",
        &[],
        &["jina", "tavily", "firecrawl"],
    );
    let environment = RunEnvironment::new(&config);

    let output = environment.run(&[
        "fetch",
        "https://user:password@example.test/article?api_key=source-canary#fragment",
        "--verbose",
    ]);
    let payload = payload(&output);

    assert_eq!(
        (
            output.status.code(),
            object_keys(&payload),
            &payload["ok"],
            &payload["error"]["code"],
            &payload["error"]["exit_code"],
            &payload["error"]["causes"][0]["provider"],
        ),
        (
            Some(4),
            vec!["error", "ok", "provider_attempts"],
            &Value::Bool(false),
            &Value::String("auth".into()),
            &Value::from(4),
            &Value::String("jina".into()),
        )
    );
    for (sink, contents) in [
        ("stdout", output.stdout.as_slice()),
        ("stderr", output.stderr.as_slice()),
    ] {
        let contents = String::from_utf8_lossy(contents);
        for secret in [canary, "source-canary", "user:password"] {
            assert!(
                !contents.contains(secret),
                "{sink} leaked protected value {secret}"
            );
        }
    }
    jina.finish_all();
}

#[test]
fn fetch_rejects_a_chain_without_configured_credentials_before_network() {
    // Jina runs anonymously without keys, so only an order without it has no configured
    // provider.
    let config = fetch_config(
        "http://127.0.0.1:9",
        &[],
        "http://127.0.0.1:9",
        &[],
        "http://127.0.0.1:9",
        &[],
        &["tavily", "firecrawl"],
    );
    let environment = RunEnvironment::new(&config);

    let output = environment.run(&["fetch", "https://example.test/article"]);
    let payload = payload(&output);

    assert_eq!(
        (
            output.status.code(),
            object_keys(&payload),
            &payload["error"]["code"],
            &payload["error"]["exit_code"],
            payload["error"]["message"].as_str().is_some_and(
                |message| message.contains("web_fetch.order has no configured provider")
            ),
            output.stderr.is_empty(),
        ),
        (
            Some(3),
            vec!["error", "ok"],
            &Value::String("config".into()),
            &Value::from(3),
            true,
            true,
        )
    );
}

fn fetch_config(
    jina_url: &str,
    jina_keys: &[&str],
    tavily_url: &str,
    tavily_keys: &[&str],
    firecrawl_url: &str,
    firecrawl_keys: &[&str],
    order: &[&str],
) -> String {
    let providers = fetch_config_with_default_order(
        jina_url,
        jina_keys,
        tavily_url,
        tavily_keys,
        firecrawl_url,
        firecrawl_keys,
    );
    format!("{providers}\n[capabilities.web_fetch]\norder = {order:?}\n")
}

fn fetch_config_with_default_order(
    jina_url: &str,
    jina_keys: &[&str],
    tavily_url: &str,
    tavily_keys: &[&str],
    firecrawl_url: &str,
    firecrawl_keys: &[&str],
) -> String {
    format!(
        r"
[providers.jina]
url = {jina_url:?}
keys = {jina_keys:?}
timeout = 30

[providers.tavily]
url = {tavily_url:?}
keys = {tavily_keys:?}
timeout = 30

[providers.firecrawl]
url = {firecrawl_url:?}
keys = {firecrawl_keys:?}
timeout = 30

[retry]
max_attempts = 1
multiplier = 1
max_wait = 0

[journal]
enabled = false
"
    )
}

/// A page body long enough to pass the content gate.
fn article() -> String {
    (1..=5)
        .map(|line| format!("Article paragraph {line} with enough words to pass the gate."))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A configuration whose only Web Fetch provider is Jina at `url`.
fn jina_only(url: &str) -> String {
    fetch_config(
        url,
        &["jina-key"],
        "http://127.0.0.1:9",
        &[],
        "http://127.0.0.1:9",
        &[],
        &["jina"],
    )
}

#[test]
fn a_fetched_page_is_written_to_the_private_cache_and_reported_as_its_document() {
    let content = article();
    let jina = Fixture::start_sequence(vec![jina(&content)]);
    let environment = RunEnvironment::new(&jina_only(&jina.url));

    let output = environment.run(&["fetch", "https://example.test/article"]);
    jina.finish();
    let payload = payload(&output);
    let path = Path::new(payload["doc"]["path"].as_str().expect("a delivered file"));

    assert_eq!(
        (
            output.status.code(),
            object_keys(&payload),
            &payload["doc"]["chars"],
            path.parent(),
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("example.test-article-")),
            fs::read_to_string(path).ok(),
        ),
        (
            Some(0),
            vec!["doc", "ok", "provider", "url"],
            &Value::from(content.chars().count()),
            Some(environment.home().join(".cache/forager/docs").as_path()),
            true,
            Some(content),
        ),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_fetch_writes_into_the_out_dir_it_names() {
    let content = article();
    let jina = Fixture::start_sequence(vec![jina(&content)]);
    let environment = RunEnvironment::new(&jina_only(&jina.url));
    let out_dir = environment.home().join("clips");

    let output = environment.run(&[
        "fetch",
        "https://example.test/article",
        "--out-dir",
        out_dir.to_str().expect("a UTF-8 path"),
    ]);
    jina.finish();
    let payload = payload(&output);
    let path = Path::new(payload["doc"]["path"].as_str().expect("a delivered file"));

    assert_eq!(
        (
            output.status.code(),
            path.parent(),
            fs::read_to_string(path).ok()
        ),
        (Some(0), Some(out_dir.as_path()), Some(content)),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_configured_log_level_prints_the_attempt_summary_on_stderr() {
    let refusal = || Response::new(401, "application/json", &jina_refusal("bad credential"));
    let jina = Fixture::start_sequence(vec![refusal(), refusal()]);
    let environment = RunEnvironment::new(&format!(
        "{}\n[log]\nlevel = \"summary\"\n",
        jina_only(&jina.url)
    ));

    let output = environment.run(&["fetch", "https://example.test/article"]);
    jina.finish_all();

    assert!(
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .any(|line| line.starts_with("forager attempts: ")),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_out_dir_that_cannot_be_written_fails_as_config_before_any_request() {
    let jina = Fixture::start_sequence(Vec::new());
    let environment = RunEnvironment::new(&jina_only(&jina.url));
    let blocker = environment.home().join("a-file");
    fs::write(&blocker, "").expect("a file where the directory should be");

    let output = environment.run(&[
        "fetch",
        "https://example.test/article",
        "--out-dir",
        blocker.join("docs").to_str().expect("a UTF-8 path"),
    ]);

    assert_eq!(
        (
            output.status.code(),
            &payload(&output)["error"]["code"],
            jina.finish_all().len(),
        ),
        (Some(3), &Value::from("config"), 0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
