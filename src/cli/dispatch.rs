use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use super::args::{Cli, Command, ConfigCommand, ExaCommand, Language};
use super::doctor;
use crate::catalog::{self, Credentials, ProviderTransport};
use crate::config::{self, ConfigError, ConfigLocation, EditError};
use crate::delivery::{self, Destination};
use crate::net::{self, RetryPolicy};
use crate::providers::{
    self, ExaSearchRequest, ExaSimilarRequest, FetchRequest, MapRequest, ProviderId,
};
use crate::types::{
    AttemptErrorKind, CapabilitySet, Deadline, ErrorKind, ErrorReport, FallbackPolicy,
    FetchOutcome, FetchResult, HnStoriesResult, JournalOutcome, MapOutcome, OptInRefusal,
    PlatformAskResult, PlatformCommentsPage, PlatformFetchResult, PlatformSearchPage,
    PlatformTranscribeResult, PolymarketHistoryResult, ProviderAttempt, SearchOutcome,
};

pub use crate::search_fanout::SearchFailure;
pub use crate::types::ExaOutcome;
pub use crate::types::ProviderError;

/// A command result ready for binary-side rendering.
#[derive(Debug)]
pub enum CommandOutput {
    /// The result of an operator command: `fields` beside `ok`, and the failure when the
    /// command did not succeed.
    Report {
        /// The command's fields, a JSON object.
        fields: Value,
        /// Notices about how the command degraded.
        warnings: Vec<String>,
        /// Why the command failed, or `None` when it succeeded.
        failure: Option<ErrorReport>,
    },
    /// A Default Search Invocation that failed after journal configuration was available.
    SearchPreflight {
        /// Stable preflight error.
        error: AppError,
        /// Search Result Journal side-channel outcome.
        journal: JournalOutcome,
    },
    /// One completed Default Search Invocation.
    Search {
        /// Main-search terminal result.
        result: Result<SearchOutcome, Box<SearchFailure>>,
        /// Search Result Journal side-channel outcome.
        journal: JournalOutcome,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed Exa terminal state.
    Exa {
        /// Provider result.
        result: Result<ExaOutcome, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed Web Fetch terminal state.
    Fetch {
        /// Fetch result; the page is already written.
        result: Result<FetchResult, ProviderError>,
        /// The host of the requested URL, without its userinfo or port.
        host: Option<String>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed platform search terminal state.
    PlatformSearch {
        /// Platform search result.
        result: Result<PlatformSearchPage, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed platform fetch terminal state.
    PlatformFetch {
        /// Platform fetch result; a full-text body is already written.
        result: Box<Result<PlatformFetchResult, ProviderError>>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed platform comments terminal state.
    PlatformComments {
        /// Comments result, in the platform's own shape.
        result: Result<PlatformCommentsPage, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed platform ask terminal state.
    PlatformAsk {
        /// Ask result, in the platform's own shape.
        result: Result<PlatformAskResult, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed transcribe terminal state.
    PlatformTranscribe {
        /// Transcribe result; the transcript is already written.
        result: Box<Result<PlatformTranscribeResult, ProviderError>>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed Hacker News stories terminal state.
    HnStories {
        /// Stories result.
        result: Result<HnStoriesResult, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed Polymarket price history terminal state.
    PolymarketHistory {
        /// History result.
        result: Result<PolymarketHistoryResult, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
    /// Typed Tavily site map terminal state.
    Map {
        /// Site map result.
        result: Result<MapOutcome, ProviderError>,
        /// How the result is presented.
        presentation: Presentation,
    },
}

impl CommandOutput {
    /// The successful result of an operator command with `fields`.
    pub(super) fn report(fields: impl Serialize) -> Result<Self, AppError> {
        Self::warned_report(fields, Vec::new())
    }

    /// The successful result of an operator command with `fields` and `warnings`.
    pub(super) fn warned_report(
        fields: impl Serialize,
        warnings: Vec<String>,
    ) -> Result<Self, AppError> {
        Ok(Self::Report {
            fields: serde_json::to_value(fields)
                .map_err(|error| AppError::Runtime(error.to_string()))?,
            warnings,
            failure: None,
        })
    }

    /// An operator command that ran and failed with `failure`.
    pub(super) fn failed(failure: ErrorReport) -> Self {
        Self::Report {
            fields: serde_json::json!({}),
            warnings: Vec::new(),
            failure: Some(failure),
        }
    }
}

/// How a retrieval command presents its result: whether the result lists every provider
/// attempt, as `--verbose` asks, and the attempt log that `log.level` selects.
#[derive(Debug)]
pub struct Presentation {
    /// Whether the result lists every provider attempt.
    pub verbose: bool,
    /// Optional terminal projection selected by `log.level`.
    pub attempt_log: Option<String>,
}

struct AppContext<P> {
    provider: P,
    runtime: tokio::runtime::Runtime,
    log_level: config::LogLevel,
}

pub(super) struct NetworkDependencies {
    pub(super) config: config::RuntimeConfig,
    pub(super) client: reqwest::Client,
    pub(super) retry_policy: RetryPolicy,
    pub(super) runtime: tokio::runtime::Runtime,
}

struct FetchContext {
    config: config::WebFetchRuntimeConfig,
    client: reqwest::Client,
    retry_policy: RetryPolicy,
    deadline: Deadline,
    runtime: tokio::runtime::Runtime,
    log_level: config::LogLevel,
}

struct SearchContext {
    config: config::RuntimeConfig,
    client: reqwest::Client,
    retry_policy: RetryPolicy,
    journal: config::JournalRuntimeConfig,
    timeout: Duration,
    runtime: tokio::runtime::Runtime,
}

impl NetworkDependencies {
    pub(super) fn load() -> Result<Self, AppError> {
        let config = config::runtime_config()?;
        let retry_policy = RetryPolicy::new(
            config.retry.max_attempts,
            config.retry.multiplier,
            Duration::from_secs(config.retry.max_wait_seconds),
        );
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::Runtime(format!("cannot start network runtime: {error}")))?;
        let client = runtime
            .block_on(async { net::build_client(config.ssl_verify) })
            .map_err(|error| AppError::Runtime(format!("cannot build HTTP client: {error}")))?;
        Ok(Self {
            config,
            client,
            retry_policy,
            runtime,
        })
    }

    /// The configuration of `platform`, once every browser route in its order passed the
    /// preflight check; a platform command reads it before it plans its route chain.
    pub(super) fn platform(
        &self,
        platform: crate::types::Platform,
    ) -> Result<&config::PlatformRuntimeConfig, AppError> {
        let config = self.config.platforms.get(platform);
        crate::platform_chain::browser_preflight(config, &self.config.browser)
            .map_err(AppError::BrowserNotReady)?;
        Ok(config)
    }
}

/// The command deadline of a `fetch` asked to finish within `timeout` seconds, three minutes
/// when it names none.
pub(super) fn fetch_deadline(timeout: Option<u64>) -> Duration {
    Duration::from_secs(timeout.unwrap_or(180))
}

/// The command deadline of an `exa` command asked to finish within `timeout` seconds, the
/// configured Exa timeout of `configured_seconds` when it names none.
pub(super) fn exa_deadline(timeout: Option<u64>, configured_seconds: u64) -> Duration {
    Duration::from_secs(timeout.unwrap_or(configured_seconds))
}

impl FetchContext {
    fn load(timeout: Option<u64>) -> Result<Self, AppError> {
        let dependencies = NetworkDependencies::load()?;
        let log_level = dependencies.config.log_level;
        let config = dependencies.config.web_fetch;
        if config.configured_provider_count() == 0 {
            return Err(AppError::Config(ConfigError::Message(
                "capabilities.web_fetch.order has no configured provider".into(),
            )));
        }
        Ok(Self {
            config,
            client: dependencies.client,
            retry_policy: dependencies.retry_policy,
            deadline: Deadline::new(fetch_deadline(timeout)),
            runtime: dependencies.runtime,
            log_level,
        })
    }

    fn fetch(self, request: FetchRequest) -> (Result<FetchOutcome, ProviderError>, Option<String>) {
        let result = self.runtime.block_on(crate::engine::fetch(
            request,
            self.config,
            self.client,
            self.retry_policy,
            self.deadline,
        ));
        let attempt_log =
            provider_attempt_log(self.log_level, &result, |outcome| &outcome.attempts);
        (result, attempt_log)
    }
}

impl SearchContext {
    fn load(timeout_seconds: u64) -> Result<Self, AppError> {
        let dependencies = NetworkDependencies::load()?;
        let config = dependencies.config;
        let journal = config.journal.clone();
        let timeout = Duration::from_secs(timeout_seconds);
        Ok(Self {
            config,
            client: dependencies.client,
            retry_policy: dependencies.retry_policy,
            journal,
            timeout,
            runtime: dependencies.runtime,
        })
    }

    fn search(
        self,
        request: providers::MainSearchRequest,
        capabilities: Option<CapabilitySet>,
        extra_sources: u16,
        fallback_override: Option<FallbackPolicy>,
    ) -> (
        Result<SearchOutcome, Box<SearchFailure>>,
        JournalOutcome,
        Option<String>,
    ) {
        let fallback = fallback_override.unwrap_or(self.config.main_search.fallback);
        let query = request.query.clone();
        let started = Instant::now();
        let deadline = Deadline::new(self.timeout);
        let (capabilities, plan_source) = search_plan(capabilities);
        let journal_capabilities = capabilities.iter().collect::<Vec<_>>();
        let result = self.runtime.block_on(crate::search_fanout::search(
            request,
            &capabilities,
            extra_sources,
            &self.config,
            crate::engine::CapabilityExecution::new(
                fallback,
                self.client.clone(),
                self.retry_policy,
                deadline,
            ),
        ));
        let journal = crate::journal::record_search(
            &self.journal,
            crate::journal::SearchRecord {
                query: &query,
                budget: self.timeout,
                elapsed: started.elapsed(),
                capabilities: &journal_capabilities,
                plan_source,
                result: &result,
            },
        );
        let attempts = match &result {
            Ok(outcome) => &outcome.attempts,
            Err(failure) => &failure.error.attempts,
        };
        let attempt_log = crate::attempt_log::render(self.config.log_level, attempts);
        (result, journal, attempt_log)
    }
}

/// The capabilities a search runs and who chose them: a search that declares none runs main
/// search only.
fn search_plan(declared: Option<CapabilitySet>) -> (CapabilitySet, crate::journal::PlanSource) {
    match declared {
        Some(capabilities) => (capabilities, crate::journal::PlanSource::Caller),
        None => (
            CapabilitySet::default(),
            crate::journal::PlanSource::DefaultMainSearchOnly,
        ),
    }
}

impl AppContext<providers::Exa> {
    fn for_exa(timeout: Option<u64>) -> Result<Self, AppError> {
        let dependencies = NetworkDependencies::load()?;
        let config = dependencies.config;
        let log_level = config.log_level;
        if !config.provider_configured(ProviderId::Exa) {
            return Err(AppError::Config(ConfigError::Message(
                "providers.exa.keys has no configured credentials".into(),
            )));
        }
        let deadline = exa_deadline(timeout, config.exa.timeout_seconds);
        let provider = providers::build_exa(
            config.exa,
            dependencies.client,
            dependencies.retry_policy,
            Deadline::new(deadline),
        );
        Ok(Self {
            provider,
            runtime: dependencies.runtime,
            log_level,
        })
    }

    fn exa_search(
        self,
        request: ExaSearchRequest,
    ) -> (Result<ExaOutcome, ProviderError>, Option<String>) {
        let result = self.runtime.block_on(self.provider.search(request));
        let attempt_log =
            provider_attempt_log(self.log_level, &result, |outcome| &outcome.attempts);
        (result, attempt_log)
    }

    fn exa_similar(
        self,
        request: ExaSimilarRequest,
    ) -> (Result<ExaOutcome, ProviderError>, Option<String>) {
        let result = self.runtime.block_on(self.provider.similar(request));
        let attempt_log =
            provider_attempt_log(self.log_level, &result, |outcome| &outcome.attempts);
        (result, attempt_log)
    }
}

impl AppContext<providers::TavilyMap> {
    fn for_tavily_map(timeout: u64) -> Result<Self, AppError> {
        let dependencies = NetworkDependencies::load()?;
        let log_level = dependencies.config.log_level;
        if !dependencies.config.provider_configured(ProviderId::Tavily) {
            return Err(AppError::Config(ConfigError::Message(
                "providers.tavily.keys has no configured credentials".into(),
            )));
        }
        let provider = providers::build_tavily_map(
            dependencies.config.tavily,
            dependencies.client,
            dependencies.retry_policy,
            Deadline::new(Duration::from_secs(timeout)),
        );
        Ok(Self {
            provider,
            runtime: dependencies.runtime,
            log_level,
        })
    }

    fn map(self, request: MapRequest) -> (Result<MapOutcome, ProviderError>, Option<String>) {
        let result = self.runtime.block_on(self.provider.map(request));
        let attempt_log =
            provider_attempt_log(self.log_level, &result, |outcome| &outcome.attempts);
        (result, attempt_log)
    }
}

/// Executes a parsed command.
///
/// # Errors
///
/// Returns [`AppError`] when arguments, configuration, standard input, or
/// persistence are invalid.
// Command dispatch stays explicit so each CLI variant remains visible in one exhaustive match.
#[expect(clippy::too_many_lines)]
pub fn run(cli: Cli) -> Result<CommandOutput, AppError> {
    match cli.command {
        Command::Search {
            query,
            capabilities,
            model,
            extra_sources,
            fallback,
            timeout,
            verbose,
        } => {
            let context = SearchContext::load(timeout)?;
            if context.config.main_search.configured_provider_count() == 0 {
                let error = AppError::Config(ConfigError::Message(
                    "search.backends has no configured credentials".into(),
                ));
                let message = error.to_string();
                let journal = crate::journal::record_search_preflight(
                    &context.journal,
                    crate::journal::SearchPreflightRecord {
                        query: &query,
                        budget: Duration::from_secs(timeout),
                        error_kind: "config",
                        message: &message,
                    },
                );
                return Ok(CommandOutput::SearchPreflight { error, journal });
            }
            let (result, journal, attempt_log) = context.search(
                providers::MainSearchRequest { query, model },
                capabilities,
                extra_sources,
                fallback,
            );
            Ok(CommandOutput::Search {
                result,
                journal,
                presentation: Presentation {
                    verbose,
                    attempt_log,
                },
            })
        }
        Command::Fetch {
            url,
            out_dir,
            timeout,
            verbose,
        } => {
            check_web_url(&url)?;
            let destination = destination(out_dir)?;
            let host = reqwest::Url::parse(&url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned));
            let (result, attempt_log) = FetchContext::load(timeout)?.fetch(FetchRequest { url });
            let result = result.and_then(|outcome| deliver_page(outcome, &destination));
            Ok(CommandOutput::Fetch {
                result,
                host,
                presentation: Presentation {
                    verbose,
                    attempt_log,
                },
            })
        }
        Command::Map {
            url,
            instructions,
            max_depth,
            max_breadth,
            limit,
            timeout,
            verbose,
        } => {
            check_web_url(&url)?;
            let (result, attempt_log) =
                AppContext::<providers::TavilyMap>::for_tavily_map(timeout)?.map(MapRequest {
                    url,
                    instructions,
                    max_depth,
                    max_breadth,
                    limit,
                    timeout_seconds: timeout,
                });
            Ok(CommandOutput::Map {
                result,
                presentation: Presentation {
                    verbose,
                    attempt_log,
                },
            })
        }
        Command::Exa {
            command:
                ExaCommand::Search {
                    query,
                    num_results,
                    search_type,
                    include_text,
                    text_max_characters,
                    include_highlights,
                    start_published_date,
                    include_domains,
                    exclude_domains,
                    category,
                    timeout,
                    verbose,
                },
        } => run_exa_search(
            ExaSearchRequest {
                query,
                num_results,
                search_type: search_type.into(),
                text_max_characters: include_text.then_some(text_max_characters),
                include_highlights,
                start_published_date,
                include_domains,
                exclude_domains,
                category,
            },
            timeout,
            verbose,
        ),
        Command::Exa {
            command:
                ExaCommand::Similar {
                    url,
                    num_results,
                    timeout,
                    verbose,
                },
        } => {
            check_web_url(&url)?;
            run_exa_similar(ExaSimilarRequest { url, num_results }, timeout, verbose)
        }
        Command::Platform { command } => super::platform::run(command),
        Command::Browser { command } => super::browser::run(command),
        Command::Config {
            command: ConfigCommand::Path,
        } => CommandOutput::report(serde_json::json!({
            "path": ConfigLocation::discover()?.config_file(),
        })),
        Command::Config {
            command: ConfigCommand::List { prefix, changed },
        } => CommandOutput::report(serde_json::json!({
            "config": config::effective_view_part(prefix.as_deref(), changed)?,
        })),
        Command::Config {
            command: ConfigCommand::Set { key, value },
        } => {
            let value = if value == "-" { read_stdin()? } else { value };
            config::set_file_value(&key, &value)?;
            CommandOutput::report(serde_json::json!({ "key": key }))
        }
        Command::Config {
            command: ConfigCommand::Unset { key },
        } => {
            let overridden = config::unset_file_value(&key)?;
            CommandOutput::warned_report(
                serde_json::json!({ "key": key }),
                overridden
                    .then(|| format!("environment override for `{key}` is still effective"))
                    .into_iter()
                    .collect(),
            )
        }
        Command::Setup {
            non_interactive: true,
            ..
        } => {
            let path = config::create_setup_template()?;
            CommandOutput::report(serde_json::json!({ "path": path }))
        }
        Command::Setup {
            non_interactive: false,
            lang,
        } => run_interactive_setup(lang),
        Command::Doctor {
            provider,
            offline,
            live,
            tier,
            platform,
            list,
            unattended,
            health,
            days,
            timeout,
            supplemental_web_search,
            query,
        } => {
            if let Some(provider) = supplemental_web_search {
                return run_supplemental_web_search(
                    provider,
                    &query.unwrap_or_default(),
                    timeout.unwrap_or(doctor::DOCTOR_TIMEOUT_SECONDS),
                );
            }
            if live {
                let selection = crate::live::LiveSelection {
                    tiers: tier,
                    provider,
                    platform,
                    unattended: unattended || doctor::ci_environment(std::env::var_os("CI")),
                };
                return doctor::run_live(
                    &selection,
                    list,
                    timeout.unwrap_or(doctor::LIVE_TIMEOUT_SECONDS),
                );
            }
            if health {
                return doctor::run_health(days.unwrap_or(crate::health::DEFAULT_DAYS));
            }
            doctor::run_report(
                provider,
                offline,
                timeout.unwrap_or(doctor::DOCTOR_TIMEOUT_SECONDS),
            )
        }
    }
}

/// Refuses a URL that cannot be requested, before any configuration is read.
fn check_web_url(url: &str) -> Result<(), AppError> {
    crate::types::web_url_problem(url).map_or(Ok(()), |problem| Err(AppError::Argument(problem)))
}

/// Runs one supplemental web search provider alone: the hidden entry behind its Live Check.
fn run_supplemental_web_search(
    provider: ProviderId,
    query: &str,
    timeout_seconds: u64,
) -> Result<CommandOutput, AppError> {
    let dependencies = NetworkDependencies::load()?;
    let mut config = dependencies.config.web_search;
    config.retain(provider);
    let outcome = dependencies
        .runtime
        .block_on(crate::engine::supplemental_web_search(
            query,
            3,
            config,
            crate::engine::CapabilityExecution::new(
                FallbackPolicy::Off,
                dependencies.client,
                RetryPolicy::new(1, 1.0, Duration::ZERO),
                Deadline::new(Duration::from_secs(timeout_seconds)),
            ),
        ));
    match outcome {
        Ok(outcome) => CommandOutput::report(serde_json::json!({
            "results": outcome.sources,
            "provider_attempts": outcome.attempts,
        })),
        Err(_) => Ok(CommandOutput::failed(ErrorReport::new(
            ErrorKind::Runtime,
            "the supplemental web search failed",
        ))),
    }
}

/// Delivers a fetched page exactly as its provider extracted it, to a file named after its URL.
/// A write failure is Runtime and never falls back to inline output.
fn deliver_page(
    outcome: FetchOutcome,
    destination: &Destination,
) -> Result<FetchResult, ProviderError> {
    let stem = outcome
        .url
        .split_once("://")
        .map_or(outcome.url.as_str(), |(_, rest)| rest)
        .to_owned();
    match delivery::deliver(&outcome.content, &stem, destination) {
        Ok(doc) => Ok(outcome.delivered(doc)),
        Err(error) => Err(ProviderError {
            kind: AttemptErrorKind::Runtime,
            message: error.to_string(),
            attempts: outcome.attempts,
            diagnostic: outcome.diagnostic,
        }),
    }
}

/// Where a command that writes a body delivers it: the caller's `--out-dir`, checked before any
/// request so a directory that cannot be written is a configuration error, or the default
/// location.
pub(super) fn destination(out_dir: Option<PathBuf>) -> Result<Destination, AppError> {
    out_dir.map_or_else(
        || Ok(Destination::default_location()),
        |path| {
            Destination::out_dir(path)
                .map_err(|error| AppError::Config(ConfigError::Message(error.to_string())))
        },
    )
}

pub(super) fn provider_attempt_log<'a, T>(
    level: config::LogLevel,
    result: &'a Result<T, ProviderError>,
    success_attempts: impl FnOnce(&'a T) -> &'a [ProviderAttempt],
) -> Option<String> {
    let attempts = match result {
        Ok(outcome) => success_attempts(outcome),
        Err(error) => &error.attempts,
    };
    crate::attempt_log::render(level, attempts)
}

fn run_exa_search(
    request: ExaSearchRequest,
    timeout: Option<u64>,
    verbose: bool,
) -> Result<CommandOutput, AppError> {
    let (result, attempt_log) = AppContext::<providers::Exa>::for_exa(timeout)?.exa_search(request);
    Ok(CommandOutput::Exa {
        result,
        presentation: Presentation {
            verbose,
            attempt_log,
        },
    })
}

fn run_exa_similar(
    request: ExaSimilarRequest,
    timeout: Option<u64>,
    verbose: bool,
) -> Result<CommandOutput, AppError> {
    let (result, attempt_log) =
        AppContext::<providers::Exa>::for_exa(timeout)?.exa_similar(request);
    Ok(CommandOutput::Exa {
        result,
        presentation: Presentation {
            verbose,
            attempt_log,
        },
    })
}

fn run_interactive_setup(language: Option<Language>) -> Result<CommandOutput, AppError> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let language = match language {
        Some(language) => language,
        None => choose_language(&mut input)?,
    };
    let mut document = config::SetupDocument::load()?;

    for (index, step) in SetupStep::ORDER.into_iter().enumerate() {
        step.announce(language, SetupStep::FIRST_NUMBER + index);
        match step {
            SetupStep::MainModel => {
                configure_model(&mut input, language, &mut document, "xai")?;
            }
            SetupStep::SupplementalProviders => configure_optional_keys(
                &mut input,
                language,
                &mut document,
                &["exa", "jina", "tavily", "firecrawl"],
            )?,
            SetupStep::PlatformRoutes => configure_optional_keys(
                &mut input,
                language,
                &mut document,
                &["serpapi", "youtube_api"],
            )?,
        }
    }

    document.save()?;
    match language {
        Language::Zh => eprintln!("配置已保存。请运行 `forager doctor` 检查配置。"),
        Language::En => eprintln!("Configuration saved. Run `forager doctor` to check it."),
    }
    CommandOutput::report(serde_json::json!({
        "path": ConfigLocation::discover()?.config_file(),
    }))
}

fn choose_language(input: &mut impl BufRead) -> Result<Language, AppError> {
    loop {
        let value = prompt_line(input, "语言 / Language [zh/en]（默认 zh）: ")?;
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "zh" | "1" => return Ok(Language::Zh),
            "en" | "2" => return Ok(Language::En),
            _ => eprintln!("请输入 zh 或 en / Enter zh or en."),
        }
    }
}

/// A step of interactive setup after the language choice, which is step 1.
#[derive(Clone, Copy)]
enum SetupStep {
    MainModel,
    SupplementalProviders,
    PlatformRoutes,
}

impl SetupStep {
    /// The number of the first step here; the language choice is step 1.
    const FIRST_NUMBER: usize = 2;

    /// The steps in the order setup runs them; each one's number follows from its place here.
    const ORDER: [Self; 3] = [
        Self::MainModel,
        Self::SupplementalProviders,
        Self::PlatformRoutes,
    ];

    fn announce(self, language: Language, number: usize) {
        match language {
            Language::Zh => eprintln!("第 {number} 步：{}", self.title(language)),
            Language::En => eprintln!("Step {number}: {}", self.title(language)),
        }
    }

    fn title(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::MainModel, Language::Zh) => "主模型",
            (Self::MainModel, Language::En) => "main model",
            (Self::SupplementalProviders, Language::Zh) => "补强 provider",
            (Self::SupplementalProviders, Language::En) => "supplemental providers",
            (Self::PlatformRoutes, Language::Zh) => "平台 route（Scholar 与 YouTube 需要自备 key）",
            (Self::PlatformRoutes, Language::En) => {
                "platform routes (Scholar and YouTube need your own key)"
            }
        }
    }
}

fn configure_optional_keys(
    input: &mut impl BufRead,
    language: Language,
    document: &mut config::SetupDocument,
    providers: &[&str],
) -> Result<(), AppError> {
    for provider in providers {
        let prompt = match language {
            Language::Zh => format!("{provider} keys（逗号分隔；回车跳过并保留现值）: "),
            Language::En => {
                format!("{provider} keys (comma-separated; Enter skips and preserves): ")
            }
        };
        if let Some(keys) = read_keys(input, &prompt)? {
            document.set_strings(&config::provider_keys_key(provider), &keys)?;
        }
    }
    Ok(())
}

fn configure_model(
    input: &mut impl BufRead,
    language: Language,
    document: &mut config::SetupDocument,
    backend: &str,
) -> Result<(), AppError> {
    let prefix = format!("providers.{backend}");
    let url_path = format!("{prefix}.url");
    let model_path = format!("{prefix}.model");
    let keys_path = format!("{prefix}.keys");
    let url = read_preserving(
        input,
        language,
        &format!("{backend} URL"),
        document.string(&url_path),
    )?;
    let keys_prompt = match language {
        Language::Zh => format!("{backend} keys（逗号分隔；回车保留现值）: "),
        Language::En => format!("{backend} keys (comma-separated; Enter preserves): "),
    };
    let keys = read_keys(input, &keys_prompt)?;
    let model = read_preserving(
        input,
        language,
        &format!("{backend} model"),
        document.string(&model_path),
    )?;

    document.set_string(&url_path, &url)?;
    if let Some(keys) = keys {
        document.set_strings(&keys_path, &keys)?;
    }
    document.set_string(&model_path, &model)?;
    Ok(())
}

fn read_preserving(
    input: &mut impl BufRead,
    language: Language,
    label: &str,
    current: &str,
) -> Result<String, AppError> {
    let prompt = match language {
        Language::Zh => format!("{label}（回车使用当前值）: "),
        Language::En => format!("{label} (Enter keeps the current value): "),
    };
    let value = prompt_line(input, &prompt)?;
    if value.is_empty() {
        Ok(current.to_owned())
    } else {
        Ok(value)
    }
}

fn read_keys(input: &mut impl BufRead, prompt: &str) -> Result<Option<Vec<String>>, AppError> {
    let value = read_secret(
        input,
        prompt,
        io::stdin().is_terminal(),
        rpassword::read_password,
    )?;
    if value.trim().is_empty() {
        return Ok(None);
    }
    let keys = value
        .split(',')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    Ok(Some(keys))
}

fn read_secret(
    input: &mut impl BufRead,
    prompt: &str,
    terminal: bool,
    read_hidden: impl FnOnce() -> io::Result<String>,
) -> Result<String, AppError> {
    if terminal {
        eprint!("{prompt}");
        io::stderr().flush().map_err(AppError::Stdin)?;
        read_hidden().map_err(AppError::Stdin)
    } else {
        prompt_line(input, prompt)
    }
}

fn prompt_line(input: &mut impl BufRead, prompt: &str) -> Result<String, AppError> {
    eprint!("{prompt}");
    io::stderr().flush().map_err(AppError::Stdin)?;
    let mut value = String::new();
    if input.read_line(&mut value).map_err(AppError::Stdin)? == 0 {
        return Err(AppError::Stdin(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "interactive setup input ended",
        )));
    }
    if value.ends_with("\r\n") {
        value.truncate(value.len() - 2);
    } else if value.ends_with('\n') {
        value.pop();
    }
    Ok(value)
}

fn read_stdin() -> Result<String, AppError> {
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .map_err(AppError::Stdin)?;
    if input.ends_with("\r\n") {
        input.truncate(input.len() - 2);
    } else if input.ends_with('\n') {
        input.pop();
    }
    Ok(input)
}

/// Application errors with stable exit categories.
#[derive(Debug, Error)]
pub enum AppError {
    /// Command arguments violate a cross-field contract.
    #[error("{0}")]
    Argument(String),
    /// A configuration could not be loaded or persisted.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A set or unset operation failed.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// The operation's only supporting route is one that users must enable themselves.
    #[error("{message}")]
    OptIn {
        /// What was refused and why.
        message: String,
        /// The route and how to enable it.
        refusal: OptInRefusal,
    },
    /// A browser route cannot run: the browser is missing or its profile never logged in.
    #[error("{0}")]
    BrowserNotReady(String),
    /// Standard input could not be read.
    #[error("cannot read standard input: {0}")]
    Stdin(io::Error),
    /// The application runtime could not execute or serialize a command.
    #[error("{0}")]
    Runtime(String),
}

impl AppError {
    /// The code this error ends its command with.
    #[must_use]
    pub fn code(&self) -> ErrorKind {
        match self {
            Self::Argument(_) | Self::Edit(EditError::Argument(_)) => ErrorKind::Argument,
            Self::Config(_) | Self::Edit(EditError::Config(_)) | Self::Stdin(_) => {
                ErrorKind::Config
            }
            Self::OptIn { .. } => ErrorKind::OptInDisabled,
            Self::BrowserNotReady(_) => ErrorKind::BrowserNotReady,
            Self::Runtime(_) => ErrorKind::Runtime,
        }
    }

    /// Returns the CLI exit status for this error.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        self.code().exit_code()
    }

    /// The failure object this error prints.
    #[must_use]
    pub fn report(&self) -> ErrorReport {
        let report = ErrorReport::new(self.code(), &self.to_string());
        match self {
            Self::OptIn { refusal, .. } => report
                .with_hint(
                    "ask the user before enabling the route: pass on `enable_steps` and `risk`",
                )
                .with_opt_in(refusal.clone()),
            Self::Config(_) | Self::Edit(EditError::Config(_)) => {
                report.with_hint("run `forager doctor --offline` to check the configuration")
            }
            Self::Argument(_)
            | Self::Edit(EditError::Argument(_))
            | Self::BrowserNotReady(_)
            | Self::Stdin(_)
            | Self::Runtime(_) => report,
        }
    }
}

/// The failure object of a provider failure: its code, message and causes, and the next step
/// when its code has one.
#[must_use]
pub fn provider_failure(error: &ProviderError) -> ErrorReport {
    let code = ErrorKind::from(error.kind);
    let causes = crate::attempt_trace::causes(&error.attempts);
    let provider = causes
        .iter()
        .rev()
        .find(|cause| cause.code == code)
        .map(|cause| cause.provider);
    let hint = match code {
        ErrorKind::Auth | ErrorKind::QuotaExhausted => provider.and_then(access_repair),
        ErrorKind::RateLimited => Some("wait before retrying, or add another key".to_owned()),
        ErrorKind::Timeout => Some("retry with a longer `--timeout`".to_owned()),
        ErrorKind::Network => Some("check the network and the URL, then retry".to_owned()),
        _ => None,
    };
    let report = ErrorReport::new(code, &error.message).with_causes(causes);
    match hint {
        Some(hint) => report.with_hint(hint),
        None => report,
    }
}

/// The repair of a provider that refused access, by how it is reached: a browser route's
/// login is the user's, a keyed provider's keys are checked by doctor, and a provider that
/// sends no key has nothing forager can repair.
fn access_repair(provider: &str) -> Option<String> {
    let id = ProviderId::parse(provider)?;
    let registration = catalog::registration(id);
    match (registration.transport, registration.credentials) {
        (ProviderTransport::Browser(_), _) => Some(format!(
            "ask the user to run `forager browser login {}` and finish what the site asks",
            catalog::route_platform(id)
        )),
        (ProviderTransport::Http, Credentials::Unused) => None,
        (ProviderTransport::Http, Credentials::Required | Credentials::Optional) => Some(format!(
            "run `forager doctor --provider {provider}` to check its keys"
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::Cursor;

    use serde_json::json;

    use super::{provider_failure, read_secret, search_plan};
    use crate::journal::PlanSource;
    use crate::types::{
        AttemptDisposition, AttemptErrorKind, AttemptTarget, ProviderAttempt, ProviderError,
    };

    #[test]
    fn an_auth_failure_hints_at_the_repair_its_route_kind_allows() {
        let hints = ["serpapi", "reddit_browser", "youtube_web"].map(|provider| {
            let error = ProviderError {
                kind: AttemptErrorKind::Auth,
                message: "refused".into(),
                attempts: vec![ProviderAttempt {
                    provider,
                    target: AttemptTarget::platform("any", "search"),
                    disposition: AttemptDisposition::Failed,
                    error_kind: Some(AttemptErrorKind::Auth),
                    http_status: Some(403),
                    duration_ms: 0,
                    credential_index: 0,
                    retry_count: 0,
                    rotation_count: 0,
                    anonymous: false,
                    message: "refused".into(),
                    model: None,
                    transport: None,
                    endpoint_host: None,
                }],
                diagnostic: None,
            };
            serde_json::to_value(provider_failure(&error)).expect("report JSON")["hint"].clone()
        });

        assert_eq!(
            hints,
            [
                json!("run `forager doctor --provider serpapi` to check its keys"),
                json!(
                    "ask the user to run `forager browser login reddit` and finish what the site asks"
                ),
                serde_json::Value::Null,
            ]
        );
    }

    #[test]
    fn a_search_runs_the_declared_capabilities_or_else_main_search_alone() {
        let plans = [None, Some("none"), Some("web_search")].map(|declared| {
            let (capabilities, source) = search_plan(
                declared.map(|declaration| declaration.parse().expect("capability set")),
            );
            (
                capabilities
                    .iter()
                    .map(crate::types::Capability::as_str)
                    .collect::<Vec<_>>(),
                source,
            )
        });

        assert_eq!(
            plans,
            [
                (Vec::new(), PlanSource::DefaultMainSearchOnly),
                (Vec::new(), PlanSource::Caller),
                (vec!["web_search"], PlanSource::Caller),
            ]
        );
    }

    #[test]
    fn read_secret_uses_hidden_reader_for_a_terminal() {
        let hidden_reader_called = Cell::new(false);
        let mut piped = Cursor::new("piped-secret\n");

        let value = read_secret(&mut piped, "secret: ", true, || {
            hidden_reader_called.set(true);
            Ok("terminal-secret".to_owned())
        })
        .expect("read terminal secret");

        assert_eq!(
            (value, hidden_reader_called.get(), piped.position()),
            ("terminal-secret".to_owned(), true, 0)
        );
    }

    #[test]
    fn read_secret_uses_bufread_for_a_pipe() {
        let hidden_reader_called = Cell::new(false);
        let mut piped = Cursor::new("piped-secret\n");

        let value = read_secret(&mut piped, "secret: ", false, || {
            hidden_reader_called.set(true);
            Ok("terminal-secret".to_owned())
        })
        .expect("read piped secret");

        assert_eq!(
            (value, hidden_reader_called.get()),
            ("piped-secret".to_owned(), false)
        );
    }
}
