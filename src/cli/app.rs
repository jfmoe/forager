//! CLI parsing and application dispatch.

mod args;
mod browser;
mod dispatch;
mod doctor;
mod invocation;
mod platform;
mod skill;

pub use crate::telemetry::Invocation;
pub use args::{Cli, CommandKind};
pub use dispatch::{
    AppError, CommandOutput, ExaOutcome, Presentation, ProviderError, SearchFailure,
    provider_failure, run,
};
pub use invocation::{RetrievalCommand, record_invocation};
