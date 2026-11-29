use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Map, Value as JsonValue, json};

use crate::redact::{CREDENTIAL_MASK, Secret, redact_url};

use super::load::load_effective_config;
use super::location::{ConfigError, EditError};
use super::schema::{Config, FieldRef, Leaf, SCHEMA, View};

/// A serialized, credential-safe view of the effective configuration.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct EffectiveConfigView(JsonValue);

/// Loads and validates the complete effective configuration.
///
/// # Errors
///
/// Returns a configuration error for malformed files, unknown keys, invalid
/// values, or unknown `FORAGER_*` variables.
pub fn effective_view() -> Result<EffectiveConfigView, ConfigError> {
    let loaded = load_effective_config()?;
    Ok(EffectiveConfigView(build_view(
        &loaded.config,
        &loaded.file_value,
        &loaded.env_paths,
    )))
}

/// The part of the effective view that `config list` asks for: the keys under `prefix`, or
/// every key, and of them only the values that are not defaults when `changed`.
///
/// # Errors
///
/// Returns an argument error for a prefix that names no key, and a configuration error for a
/// configuration that cannot be loaded.
pub fn effective_view_part(prefix: Option<&str>, changed: bool) -> Result<JsonValue, EditError> {
    if let Some(prefix) = prefix
        && !SCHEMA.iter().any(|leaf| under(leaf.path, prefix))
    {
        return Err(EditError::Argument(format!(
            "no configuration key is `{prefix}` or starts with `{prefix}.`"
        )));
    }
    let loaded = load_effective_config()?;
    Ok(view_part(
        &loaded.config,
        &loaded.file_value,
        &loaded.env_paths,
        prefix,
        changed,
    ))
}

fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn build_view(config: &Config, file: &toml::Value, environment: &HashSet<String>) -> JsonValue {
    view_part(config, file, environment, None, false)
}

/// The view of the leaves under `prefix`, or of every leaf without one; with `changed`, only
/// of the leaves a file or the environment sets.
fn view_part(
    config: &Config,
    file: &toml::Value,
    environment: &HashSet<String>,
    prefix: Option<&str>,
    changed: bool,
) -> JsonValue {
    let mut root = Map::new();
    for leaf in SCHEMA {
        let source = source(leaf.path, file, environment);
        if prefix.is_none_or(|prefix| under(leaf.path, prefix)) && !(changed && source == "default")
        {
            insert_path(&mut root, leaf.path, project_leaf(leaf, config, source));
        }
    }
    JsonValue::Object(root)
}

fn project_leaf(leaf: &Leaf, config: &Config, source: &'static str) -> JsonValue {
    match (leaf.view, (leaf.get)(config)) {
        (View::Keys, FieldRef::Secrets(keys)) => key_value(keys, source),
        (View::Url, FieldRef::String(value)) => leaf_value(&json!(redact_url(value)), source),
        (View::Plain, FieldRef::String(value)) => leaf_value(&json!(value), source),
        (View::Plain, FieldRef::Bool(value)) => leaf_value(&json!(value), source),
        (View::Plain, FieldRef::U64(value)) => leaf_value(&json!(value), source),
        (View::Plain, FieldRef::F64(value)) => leaf_value(&json!(value), source),
        (View::Plain, FieldRef::Strings(value)) => leaf_value(&json!(value), source),
        _ => unreachable!("schema view must match its field accessor"),
    }
}

fn insert_path(root: &mut Map<String, JsonValue>, path: &str, value: JsonValue) {
    let mut object = root;
    let mut segments = path.split('.').peekable();
    while let Some(segment) = segments.next() {
        if segments.peek().is_none() {
            object.insert(segment.to_owned(), value);
            return;
        }
        object = object
            .entry(segment)
            .or_insert_with(|| JsonValue::Object(Map::new()))
            .as_object_mut()
            .expect("schema path prefixes must be objects");
    }
}

fn leaf_value(value: &JsonValue, source: &'static str) -> JsonValue {
    json!({"value": value, "source": source})
}

fn key_value(keys: &[Secret], source: &'static str) -> JsonValue {
    json!({
        "value": vec![CREDENTIAL_MASK; keys.len()],
        "source": source,
        "configured": !keys.is_empty(),
        "key_count": keys.len(),
    })
}

fn source(path: &str, file: &toml::Value, environment: &HashSet<String>) -> &'static str {
    if environment.contains(path) {
        "env"
    } else if toml_contains(file, path) {
        "file"
    } else {
        "default"
    }
}

fn toml_contains(value: &toml::Value, path: &str) -> bool {
    path.split('.')
        .try_fold(value, |value, segment| value.get(segment))
        .is_some()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::json;

    use super::{build_view, view_part};
    use crate::config::schema::Config;
    use crate::redact::Secret;

    #[test]
    fn schema_views_project_plain_url_and_keys_at_nested_paths() {
        let mut config = Config::default();
        config.search.fallback = "off".into();
        config.providers.tavily.url = "https://user:pass@example.test/?token=secret".into();
        config.providers.tavily.keys = vec![Secret::from("canary")];
        let file: toml::Value = toml::from_str(
            "[providers.tavily]\nurl = \"https://user:pass@example.test/?token=secret\"\n",
        )
        .expect("parse file layer");
        let environment = HashSet::from(["providers.tavily.keys".to_owned()]);

        let view = build_view(&config, &file, &environment);

        assert_eq!(
            (
                &view["search"]["fallback"],
                &view["providers"]["tavily"]["url"],
                &view["providers"]["tavily"]["keys"],
            ),
            (
                &json!({"value": "off", "source": "default"}),
                &json!({"value": "https://example.test/?token=********", "source": "file"}),
                &json!({
                    "value": ["********"],
                    "source": "env",
                    "configured": true,
                    "key_count": 1
                }),
            )
        );
    }

    #[test]
    fn the_default_web_fetch_order_is_listed_from_the_default_layer() {
        let view = build_view(
            &Config::default(),
            &toml::Value::Table(toml::Table::new()),
            &HashSet::new(),
        );

        assert_eq!(
            view["capabilities"]["web_fetch"]["order"],
            json!({"value": ["firecrawl", "jina", "tavily"], "source": "default"})
        );
    }

    #[test]
    fn a_listed_part_keeps_the_keys_under_its_prefix_and_with_changed_only_the_set_ones() {
        let file: toml::Value =
            toml::from_str("[providers.tavily]\ntimeout = 9\n").expect("parse file layer");
        let environment = HashSet::from(["providers.exa.timeout".to_owned()]);
        let mut config = Config::default();
        config.providers.tavily.timeout = 9;
        config.providers.exa.timeout = 7;
        let listed = |prefix: &str, changed: bool| {
            view_part(&config, &file, &environment, Some(prefix), changed)
        };

        let tavily = listed("providers.tavily", false);
        assert_eq!(
            (
                tavily["providers"].as_object().map(serde_json::Map::len),
                tavily["providers"]["tavily"]["timeout"]["source"].clone(),
                tavily["providers"]["tavily"]["url"]["source"].clone(),
                listed("providers", true),
                listed("providers.tav", false),
            ),
            (
                Some(1),
                json!("file"),
                json!("default"),
                json!({"providers": {
                    "exa": {"timeout": {"value": 7, "source": "env"}},
                    "tavily": {"timeout": {"value": 9, "source": "file"}},
                }}),
                json!({}),
            )
        );
    }

    #[test]
    fn a_prefix_that_names_no_key_is_an_argument_error_that_names_it() {
        let error = super::effective_view_part(Some("providers.no_such_provider"), false)
            .expect_err("an unknown prefix");

        assert!(
            matches!(&error, super::EditError::Argument(message) if message.contains("providers.no_such_provider")),
            "{error:?}"
        );
    }
}
