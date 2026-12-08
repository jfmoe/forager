//! The product skill as forager delivers it: the guide that `forager skill show` prints, embedded
//! at build time, and the skill stub that `forager skill setup` installs into an agent's skill
//! directory.

mod guide;
mod stub;

pub(crate) use guide::{Topic, show};
#[cfg(test)]
pub(crate) use stub::{Action, Agent, State, TargetReport};
pub(crate) use stub::{InstallReport, remove, setup, status, targets};
