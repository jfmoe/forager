use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::Value;

use crate::catalog::{self, AccountCheck, ProviderId, ProviderRegistration, ProviderTransport};
use crate::config::{self, RuntimeConfig};
use crate::health::{self, HealthReport};
use crate::net::{self, RetryPolicy};
use crate::providers::{self, KeyAccount, KeyQuota};
use crate::rate_limit::RateLimiter;
use crate::redact::{Secret, redact_credentials};
use crate::state_file;
use crate::types::{AttemptErrorKind, Deadline, ErrorKind, ErrorReport, Platform};

static PROBE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The all-provider report, in the shallow mode or the offline mode.
#[derive(Debug, Serialize)]
pub(crate) struct DoctorReport {
    mode: &'static str,
    providers: Vec<ProviderStatus>,
    state_directories: StateDirectories,
    permission_warnings: Vec<String>,
    /// What the health summary found failing, degraded or overdue, when it found anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    health: Option<String>,
}

/// The health summary, and whether telemetry is still being written: with it off, an empty
/// summary is not a healthy one.
#[derive(Debug, Serialize)]
pub(crate) struct HealthSummary {
    telemetry_enabled: bool,
    #[serde(flatten)]
    report: HealthReport,
}

#[derive(Debug, Serialize)]
struct StateDirectories {
    state: DirectoryStatus,
    journal: JournalStatus,
}

impl StateDirectories {
    /// Each checked directory that is not writable.
    fn unwritable(&self) -> impl Iterator<Item = &DirectoryStatus> {
        [Some(&self.state), self.journal.directory.as_ref()]
            .into_iter()
            .flatten()
            .filter(|directory| !directory.writable)
    }
}

/// Whether a state directory can be written; one that cannot says why and what to do.
#[derive(Debug, Serialize)]
struct DirectoryStatus {
    writable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

/// A disabled journal writes nothing, so its directory is not checked.
#[derive(Debug, Serialize)]
struct JournalStatus {
    enabled: bool,
    #[serde(flatten)]
    directory: Option<DirectoryStatus>,
}

#[derive(Debug, Serialize)]
struct ProviderStatus {
    provider: &'static str,
    configured: bool,
    key_count: usize,
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reachable: Option<bool>,
    /// The browser preflight result of an enabled browser route, in the offline mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    preflight: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    /// The next check for a configured provider that did not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

/// The report on one provider: its configuration, its prerequisites and, for a provider that
/// declares one, its account check. It sends no other request and opens no page.
#[derive(Debug, Serialize)]
pub(crate) struct ProviderReport {
    mode: &'static str,
    provider: &'static str,
    configured: bool,
    key_count: usize,
    source: String,
    deadline_seconds: u64,
    checks: Vec<CheckStatus>,
    /// One entry per configured key, only for a provider that declares an account check.
    #[serde(skip_serializing_if = "Option::is_none")]
    keys: Option<Vec<KeyStatus>>,
    /// Why the report failed; the binary prints it as the standard `error`.
    #[serde(skip)]
    failure: Option<ErrorReport>,
}

impl ProviderReport {
    /// Why the report failed, or `None` when the provider is ready.
    pub(crate) fn failure(&self) -> Option<&ErrorReport> {
        self.failure.as_ref()
    }
}

impl DoctorReport {
    /// Why the report failed, or `None` when every configured provider answered and every
    /// state directory is writable. Each problem carries its own hint, which the error repeats
    /// when it is the only one.
    pub(crate) fn failure(&self) -> Option<ErrorReport> {
        let unanswered = self
            .providers
            .iter()
            .filter(|provider| provider.configured && provider.reachable == Some(false))
            .collect::<Vec<_>>();
        let unwritable = self.state_directories.unwritable().collect::<Vec<_>>();
        let mut problems = Vec::new();
        if !unanswered.is_empty() {
            let names = unanswered
                .iter()
                .map(|provider| provider.provider)
                .collect::<Vec<_>>();
            problems.push(format!(
                "configured providers did not answer: {}",
                names.join(", ")
            ));
        }
        if !unwritable.is_empty() {
            problems.push("a state directory is not writable, see `state_directories`".into());
        }
        if problems.is_empty() {
            return None;
        }
        let code = if unanswered.is_empty() {
            ErrorKind::Runtime
        } else {
            ErrorKind::Network
        };
        let mut hints = unanswered
            .iter()
            .filter_map(|provider| provider.hint.as_deref())
            .chain(
                unwritable
                    .iter()
                    .filter_map(|directory| directory.hint.as_deref()),
            );
        let hint = match (hints.next(), hints.next()) {
            (Some(only), None) => only.to_owned(),
            _ => "each provider and directory that failed has its own `hint`".to_owned(),
        };
        Some(ErrorReport::new(code, &problems.join("; ")).with_hint(hint))
    }
}

#[derive(Debug, Serialize)]
struct CheckStatus {
    name: &'static str,
    transport: &'static str,
    ok: bool,
}

/// The account report of one key, named by its position in the pool. A service that reports
/// search quotas adds them; a quota it did not report is `null`.
#[derive(Debug, Serialize)]
struct KeyStatus {
    key_index: usize,
    ok: bool,
    #[serde(flatten)]
    quota: Option<QuotaStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_kind: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct QuotaStatus {
    searches_left: Option<i64>,
    plan_searches_left: Option<i64>,
    this_month_usage: Option<i64>,
    this_hour_searches: Option<i64>,
    hourly_limit: Option<i64>,
}

/// What an account check found; `failure` is the first failing key, which fails the check.
struct AccountOutcome {
    checks: Vec<CheckStatus>,
    keys: Option<Vec<KeyStatus>>,
    failure: Option<CheckFailure>,
}

struct CheckFailure {
    kind: AttemptErrorKind,
    message: String,
}

/// The effective view that `config list` prints, and the runtime configuration.
fn load_configuration() -> Result<(Value, RuntimeConfig), config::ConfigError> {
    let effective = serde_json::to_value(config::effective_view()?)
        .map_err(|error| config::ConfigError::Message(error.to_string()))?;
    Ok((effective, config::runtime_config()?))
}

/// Completes an all-provider report: it fails when a state directory is not writable or a
/// configured provider did not answer.
fn report(
    mode: &'static str,
    providers: Vec<ProviderStatus>,
    runtime: &RuntimeConfig,
) -> Result<DoctorReport, config::ConfigError> {
    Ok(DoctorReport {
        mode,
        providers,
        state_directories: state_directories(runtime),
        permission_warnings: permission_warnings()?,
        health: health::report(health::DEFAULT_DAYS, Utc::now()).attention(),
    })
}

pub(crate) fn shallow(timeout_seconds: u64) -> Result<DoctorReport, config::ConfigError> {
    let (effective, runtime_config) = load_configuration()?;
    let deadline = Deadline::new(Duration::from_secs(timeout_seconds));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| config::ConfigError::Message(error.to_string()))?;
    let client = runtime
        .block_on(async { net::build_client(runtime_config.ssl_verify) })
        .map_err(|error| config::ConfigError::Message(error.to_string()))?;
    let checks =
        runtime.block_on(async {
            join_all(catalog::registrations().iter().map(|registration| {
                shallow_check(registration, &runtime_config, &client, deadline)
            }))
            .await
        });
    let providers = catalog::registrations()
        .iter()
        .zip(checks)
        .map(|(registration, check)| status(registration.id, &effective, check, &runtime_config))
        .collect::<Vec<_>>();
    report("shallow", providers, &runtime_config)
}

/// Runs the shallow report's checks that send nothing. No provider needs to be configured, so
/// only the state directories can fail it.
pub(crate) fn offline() -> Result<DoctorReport, config::ConfigError> {
    let (effective, runtime_config) = load_configuration()?;
    let providers = catalog::registrations()
        .iter()
        .map(|registration| {
            let finding = offline_finding(local_check(registration, &runtime_config));
            status(registration.id, &effective, finding, &runtime_config)
        })
        .collect();
    report("offline", providers, &runtime_config)
}

/// The health summary of the `days` before now. It exits 4 when something is failing, degraded
/// or overdue, so a scheduled job can act on its exit code.
pub(crate) fn health(days: u32) -> Result<(HealthSummary, u8), config::ConfigError> {
    let telemetry_enabled = config::telemetry_enabled()?;
    let report = health::report(days, Utc::now());
    let exit_code = if report.ok() { 0 } else { 4 };
    Ok((
        HealthSummary {
            telemetry_enabled,
            report,
        },
        exit_code,
    ))
}

pub(crate) fn one_provider(
    provider: ProviderId,
    timeout_seconds: u64,
) -> Result<ProviderReport, config::ConfigError> {
    let (effective, runtime_config) = load_configuration()?;
    let unconfigured = unconfigured_reason(provider, &runtime_config);
    let provider_status = status(
        provider,
        &effective,
        ProviderFinding {
            configured: unconfigured.is_none(),
            check: None,
            message: None,
        },
        &runtime_config,
    );
    if let Some(reason) = unconfigured {
        return Ok(ProviderReport {
            mode: "provider",
            provider: provider.name(),
            configured: false,
            key_count: 0,
            source: provider_status.source,
            deadline_seconds: timeout_seconds,
            checks: Vec::new(),
            keys: None,
            failure: Some(ErrorReport::new(ErrorKind::Config, &reason)),
        });
    }
    let outcome = match catalog::registration(provider).account_check {
        Some(check) => run_account_check(provider, check, &runtime_config, timeout_seconds)?,
        None => AccountOutcome {
            checks: Vec::new(),
            keys: None,
            failure: None,
        },
    };
    Ok(ProviderReport {
        mode: "provider",
        provider: provider.name(),
        configured: true,
        key_count: provider_status.key_count,
        source: provider_status.source,
        deadline_seconds: timeout_seconds,
        checks: outcome.checks,
        keys: outcome.keys,
        failure: outcome
            .failure
            .map(|failure| ErrorReport::new(ErrorKind::from(failure.kind), &failure.message)),
    })
}

fn run_account_check(
    provider: ProviderId,
    check: AccountCheck,
    config: &RuntimeConfig,
    timeout_seconds: u64,
) -> Result<AccountOutcome, config::ConfigError> {
    let retry_policy = RetryPolicy::new(
        config.retry.max_attempts,
        config.retry.multiplier,
        Duration::from_secs(config.retry.max_wait_seconds),
    );
    let deadline = Deadline::new(Duration::from_secs(timeout_seconds));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| config::ConfigError::Message(error.to_string()))?;
    let client = runtime
        .block_on(async { net::build_client(config.ssl_verify) })
        .map_err(|error| config::ConfigError::Message(error.to_string()))?;
    let route_config = config::platform_route_config(provider, &config.platform_routes)
        .expect("an account check belongs to a platform route");
    let accounts = runtime.block_on(providers::route_accounts(
        route_config,
        client,
        retry_policy,
        deadline,
    ));
    Ok(account_outcome(provider, accounts, check))
}

/// Reports every key's account; the first failing key, named by its config position, fails the
/// check.
fn account_outcome(
    provider: ProviderId,
    accounts: Vec<KeyAccount>,
    AccountCheck { name, transport }: AccountCheck,
) -> AccountOutcome {
    let keys_key = config::provider_keys_key(provider.name());
    let mut failure = None;
    let keys = accounts
        .into_iter()
        .enumerate()
        .map(
            |(
                key_index,
                KeyAccount {
                    quota,
                    failure: key_failure,
                },
            )| {
                let error_kind = key_failure.as_ref().map(|error| error.kind.as_str());
                if let Some(error) = key_failure {
                    failure.get_or_insert_with(|| CheckFailure {
                        kind: error.kind,
                        message: format!("{keys_key}[{key_index}]: {}", error.message),
                    });
                }
                KeyStatus {
                    key_index,
                    ok: error_kind.is_none(),
                    quota: quota_status(quota),
                    error_kind,
                }
            },
        )
        .collect();
    AccountOutcome {
        checks: vec![CheckStatus {
            name,
            transport,
            ok: failure.is_none(),
        }],
        keys: Some(keys),
        failure,
    }
}

/// Reports a key's quota: nothing for a service that reports none, and every field `null` when
/// the check could not read it.
fn quota_status(quota: Option<KeyQuota>) -> Option<QuotaStatus> {
    let read = match quota? {
        KeyQuota::Unread => None,
        KeyQuota::Read(quota) => Some(quota),
    };
    Some(QuotaStatus {
        searches_left: read.map(|quota| quota.searches_left),
        plan_searches_left: read.map(|quota| quota.plan_searches_left),
        this_month_usage: read.map(|quota| quota.this_month_usage),
        this_hour_searches: read.map(|quota| quota.this_hour_searches),
        hourly_limit: read.map(|quota| quota.hourly_limit),
    })
}

async fn probe_reachability(
    client: reqwest::Client,
    url: String,
    limiter: Option<RateLimiter>,
    deadline: Deadline,
) -> bool {
    if !endpoint_is_valid(&url) {
        return false;
    }
    // A paced endpoint counts the probe against its request spacing like any other send.
    let _permit = match &limiter {
        Some(limiter) => match limiter.acquire(deadline).await {
            Ok(permit) => Some(permit),
            Err(_) => return false,
        },
        None => None,
    };
    let Some(remaining) = deadline.remaining() else {
        return false;
    };
    matches!(
        tokio::time::timeout(remaining, client.get(url).send()).await,
        Ok(Ok(_))
    )
}

/// What doctor learns about one provider without sending a request.
enum LocalCheck {
    /// A platform route that users must enable, while no order lists it.
    NotEnabled,
    Http {
        configured: bool,
        anonymous: bool,
    },
    /// The browser preflight check, which launches no browser and opens no site.
    Browser {
        preflight: Result<(), String>,
    },
}

/// Checks a provider without sending a request. A platform route that users must enable takes
/// part only when an order enables it.
fn local_check(registration: &ProviderRegistration, runtime: &RuntimeConfig) -> LocalCheck {
    let id = registration.id;
    if catalog::is_opt_in_route(id) && !route_enabled(id, runtime) {
        return LocalCheck::NotEnabled;
    }
    match registration.transport {
        ProviderTransport::Http => LocalCheck::Http {
            configured: runtime.provider_configured(id),
            anonymous: registration.lacks_optional_keys(runtime.provider_runtime(id).keys.len()),
        },
        ProviderTransport::Browser(_) => LocalCheck::Browser {
            preflight: providers::browser_preflight(id, &runtime.browser),
        },
    }
}

/// What a report states about one provider.
struct ProviderFinding {
    configured: bool,
    check: Option<ProviderCheck>,
    message: Option<String>,
}

/// The one check a report ran on a provider beyond its configuration.
enum ProviderCheck {
    Reachable(bool),
    Preflight(bool),
}

fn offline_finding(check: LocalCheck) -> ProviderFinding {
    match check {
        LocalCheck::NotEnabled => ProviderFinding {
            configured: false,
            check: None,
            message: None,
        },
        LocalCheck::Http {
            configured,
            anonymous,
        } => ProviderFinding {
            configured,
            check: None,
            message: anonymous_note(anonymous),
        },
        LocalCheck::Browser { preflight } => ProviderFinding {
            configured: true,
            check: Some(ProviderCheck::Preflight(preflight.is_ok())),
            message: preflight.err(),
        },
    }
}

/// Checks an HTTP provider by a GET to its endpoint, and a browser route by its preflight
/// check.
async fn shallow_check(
    registration: &ProviderRegistration,
    runtime: &RuntimeConfig,
    client: &reqwest::Client,
    deadline: Deadline,
) -> ProviderFinding {
    let id = registration.id;
    match local_check(registration, runtime) {
        LocalCheck::NotEnabled => ProviderFinding {
            configured: false,
            check: Some(ProviderCheck::Reachable(false)),
            message: None,
        },
        LocalCheck::Http {
            configured,
            anonymous,
        } => ProviderFinding {
            configured,
            check: Some(ProviderCheck::Reachable(
                probe_reachability(
                    client.clone(),
                    provider_endpoint(id, runtime).to_owned(),
                    providers::route_limiter(id),
                    deadline,
                )
                .await,
            )),
            message: anonymous_note(anonymous),
        },
        // The shallow report has always called a browser route's preflight check `reachable`.
        LocalCheck::Browser { preflight } => ProviderFinding {
            configured: true,
            check: Some(ProviderCheck::Reachable(preflight.is_ok())),
            message: preflight.err(),
        },
    }
}

fn anonymous_note(anonymous: bool) -> Option<String> {
    anonymous.then(|| "runs anonymously without keys".to_owned())
}

/// Returns why the provider is not configured for use, or `None` when it is. A platform route
/// that users must enable (one driving a browser, or one reading undocumented endpoints) runs
/// only when a platform order enables it; every provider also needs its prerequisites.
fn unconfigured_reason(provider: ProviderId, runtime: &RuntimeConfig) -> Option<String> {
    if catalog::is_opt_in_route(provider) && !route_enabled(provider, runtime) {
        return Some(format!(
            "no platform order lists `{}`; add it to the order to enable it",
            provider.name()
        ));
    }
    providers::route_prerequisites(provider, runtime).err()
}

/// Returns whether any platform order lists the route.
fn route_enabled(id: ProviderId, runtime: &RuntimeConfig) -> bool {
    !enabled_platforms(id, runtime).is_empty()
}

/// Returns the platforms whose order lists the route.
fn enabled_platforms(id: ProviderId, runtime: &RuntimeConfig) -> Vec<Platform> {
    catalog::PLATFORMS
        .iter()
        .filter(|platform| platform.contains(id))
        .filter(|platform| {
            runtime
                .platforms
                .get(platform.platform)
                .entries()
                .iter()
                .any(|entry| entry.id() == id)
        })
        .map(|platform| platform.platform)
        .collect()
}

fn provider_endpoint(id: ProviderId, runtime: &RuntimeConfig) -> &str {
    runtime.provider_runtime(id).endpoint
}

fn status(
    id: ProviderId,
    effective: &Value,
    finding: ProviderFinding,
    runtime: &RuntimeConfig,
) -> ProviderStatus {
    let key_count = runtime.provider_runtime(id).keys.len();
    ProviderStatus {
        provider: id.name(),
        configured: finding.configured,
        key_count,
        source: effective["providers"][id.name()]["keys"]["source"]
            .as_str()
            .unwrap_or("default")
            .to_owned(),
        reachable: match finding.check {
            Some(ProviderCheck::Reachable(reachable)) => Some(reachable),
            _ => None,
        },
        preflight: match finding.check {
            Some(ProviderCheck::Preflight(passed)) => Some(passed),
            _ => None,
        },
        message: finding.message,
        hint: (finding.configured
            && matches!(finding.check, Some(ProviderCheck::Reachable(false))))
        .then(|| {
            format!(
                "run `forager doctor --provider {}` for its detail",
                id.name()
            )
        }),
    }
}

fn endpoint_is_valid(value: &str) -> bool {
    reqwest::Url::parse(value)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

/// Checks that each state directory forager writes can be created and written privately.
fn state_directories(runtime: &RuntimeConfig) -> StateDirectories {
    let credentials = &runtime.journal.credentials;
    let state = match state_file::state_directory() {
        Some(path) => directory_status(&path, credentials, "set XDG_STATE_HOME to one"),
        None => DirectoryStatus {
            writable: false,
            message: Some("XDG_STATE_HOME and HOME do not resolve to an absolute path".into()),
            hint: Some("set XDG_STATE_HOME to an absolute path".into()),
        },
    };
    let journal = JournalStatus {
        enabled: runtime.journal.enabled,
        directory: runtime.journal.enabled.then(|| {
            directory_status(
                &runtime.journal.dir,
                credentials,
                "set `journal.dir` to one",
            )
        }),
    };
    StateDirectories { state, journal }
}

/// Whether `path` can be written; `elsewhere` says how to choose another directory.
fn directory_status(path: &Path, credentials: &[Secret], elsewhere: &str) -> DirectoryStatus {
    match probe_private_directory(path) {
        Ok(()) => DirectoryStatus {
            writable: true,
            message: None,
            hint: None,
        },
        Err(error) => DirectoryStatus {
            writable: false,
            message: Some(redact_credentials(&error.to_string(), credentials)),
            hint: Some(redact_credentials(
                &format!(
                    "make {} a writable directory, or {elsewhere}",
                    path.display()
                ),
                credentials,
            )),
        },
    }
}

/// Creates `path` as a private directory and writes and removes a private file in it.
pub(crate) fn probe_private_directory(path: &Path) -> io::Result<()> {
    config::ensure_private_directory(path)?;
    let sequence = PROBE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let probe = path.join(format!(
        ".forager-doctor-probe-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    let result = config::create_private_file(&probe).and_then(|file| file.sync_all());
    let cleanup = fs::remove_file(&probe);
    result.and(cleanup)
}

fn permission_warnings() -> Result<Vec<String>, config::ConfigError> {
    let file = config::ConfigLocation::discover()?.config_file();
    let mut warnings = Vec::new();
    check_permissions(
        file.parent().expect("configuration file has a parent"),
        0o700,
        "config directory",
        &mut warnings,
    );
    if file.exists() {
        check_permissions(&file, 0o600, "config file", &mut warnings);
    }
    Ok(warnings)
}

fn check_permissions(
    path: &std::path::Path,
    expected: u32,
    label: &str,
    warnings: &mut Vec<String>,
) {
    match config::has_private_permissions(path, expected) {
        Ok(true) => {}
        Ok(false) => warnings.push(format!(
            "{label} permissions are too broad; expected {expected:04o}"
        )),
        Err(error) => warnings.push(format!("{label} permissions cannot be inspected: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        DoctorReport, ProviderCheck, ProviderFinding, ProviderStatus, state_directories, status,
    };
    use crate::catalog::ProviderId;
    use crate::config::{RuntimeConfig, runtime_config_from_toml};

    fn checked(provider: ProviderId, answered: bool, runtime: &RuntimeConfig) -> ProviderStatus {
        let finding = ProviderFinding {
            configured: true,
            check: Some(ProviderCheck::Reachable(answered)),
            message: None,
        };
        status(provider, &json!({}), finding, runtime)
    }

    /// The report's own JSON and its `error`, over `providers` and the state directories of a
    /// configuration whose journal directory is `journal`.
    fn reported(
        providers: &[(ProviderId, bool)],
        journal: &std::path::Path,
    ) -> (Value, Option<Value>) {
        let runtime = runtime_config_from_toml(&format!("[journal]\ndir = {journal:?}\n"))
            .expect("valid configuration");
        let report = DoctorReport {
            mode: "shallow",
            providers: providers
                .iter()
                .map(|(provider, answered)| checked(*provider, *answered, &runtime))
                .collect(),
            state_directories: state_directories(&runtime),
            permission_warnings: Vec::new(),
            health: None,
        };
        (
            serde_json::to_value(&report).expect("report JSON"),
            report
                .failure()
                .map(|failure| serde_json::to_value(failure).expect("error JSON")),
        )
    }

    #[test]
    fn every_provider_that_did_not_answer_and_an_unwritable_directory_has_its_own_hint() {
        let root = tempfile::tempdir().expect("a directory");
        let blocked = root.path().join("journal");
        std::fs::write(&blocked, "not a directory").expect("block the journal directory");

        let (report, error) = reported(
            &[
                (ProviderId::Exa, false),
                (ProviderId::Jina, false),
                (ProviderId::Tavily, true),
            ],
            &blocked,
        );

        let error = error.expect("a failure");
        assert_eq!(
            (
                report["providers"]
                    .as_array()
                    .expect("providers")
                    .iter()
                    .map(|provider| provider["hint"].clone())
                    .collect::<Vec<_>>(),
                report["state_directories"]["journal"]["hint"].clone(),
                &error["code"],
                &error["message"],
                &error["hint"],
            ),
            (
                vec![
                    json!("run `forager doctor --provider exa` for its detail"),
                    json!("run `forager doctor --provider jina` for its detail"),
                    Value::Null,
                ],
                json!(format!(
                    "make {} a writable directory, or set `journal.dir` to one",
                    blocked.display()
                )),
                &json!("network"),
                &json!(
                    "configured providers did not answer: exa, jina; a state directory is not writable, see `state_directories`"
                ),
                &json!("each provider and directory that failed has its own `hint`"),
            )
        );
    }

    #[test]
    fn a_single_problem_s_hint_is_the_error_s_hint() {
        let root = tempfile::tempdir().expect("a directory");
        let blocked = root.path().join("journal");
        std::fs::write(&blocked, "not a directory").expect("block the journal directory");

        let errors = [
            reported(&[(ProviderId::Exa, false)], root.path()).1,
            reported(&[(ProviderId::Exa, true)], &blocked).1,
            reported(&[(ProviderId::Exa, true)], root.path()).1,
        ];

        assert_eq!(
            errors.map(|error| error.map(|error| (error["code"].clone(), error["hint"].clone()))),
            [
                Some((
                    json!("network"),
                    json!("run `forager doctor --provider exa` for its detail")
                )),
                Some((
                    json!("runtime"),
                    json!(format!(
                        "make {} a writable directory, or set `journal.dir` to one",
                        blocked.display()
                    ))
                )),
                None,
            ]
        );
    }
}
