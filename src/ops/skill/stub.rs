//! The skill stub and the agent skill directories it is installed into. The stub is the one file
//! of the installable skill directory, embedded here so `forager skill setup` writes the bytes
//! `npx skills add` copies. Its front matter carries its version, which also marks a stub as one
//! forager wrote.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

const STUB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/skills/forager/SKILL.md"
));
const STUB_FILE: &str = "SKILL.md";
/// The front-matter key, under `metadata`, that holds the stub's version.
const VERSION_KEY: &str = "forager-stub-version:";
/// The variable that names the user's home directory, the profile directory on Windows.
const HOME_VARIABLE: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
const CLAUDE_CONFIG_VARIABLE: &str = "CLAUDE_CONFIG_DIR";

/// Why the skill directories cannot be found.
#[derive(Debug, Error)]
pub(crate) enum SkillError {
    #[error("cannot find the agent skill directories: set {0} to an absolute path")]
    Unresolvable(&'static str),
}

/// An agent whose personal skill directory receives the stub.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Agent {
    /// Claude Code, under its configuration directory.
    ClaudeCode,
    /// The shared agents directory that Codex and other agents read.
    Agents,
}

/// One skill directory the stub is installed into.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Target {
    pub(crate) agent: Agent,
    /// The skill's own directory, which holds the stub file.
    pub(crate) path: PathBuf,
}

/// The skill directories of the agents setup serves, from the environment `variable` reads.
pub(crate) fn targets(
    variable: impl Fn(&str) -> Option<OsString>,
) -> Result<Vec<Target>, SkillError> {
    let absolute = |name: &'static str| {
        variable(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .map(|path| {
                if path.is_absolute() {
                    Ok(path)
                } else {
                    Err(SkillError::Unresolvable(name))
                }
            })
    };
    let home = absolute(HOME_VARIABLE).ok_or(SkillError::Unresolvable(HOME_VARIABLE))??;
    let claude = absolute(CLAUDE_CONFIG_VARIABLE).unwrap_or_else(|| Ok(home.join(".claude")))?;
    Ok(vec![
        Target {
            agent: Agent::ClaudeCode,
            path: claude.join("skills").join("forager"),
        },
        Target {
            agent: Agent::Agents,
            path: home.join(".agents").join("skills").join("forager"),
        },
    ])
}

/// What a target's skill directory holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    /// No skill named forager.
    Missing,
    /// The stub this binary carries.
    Current,
    /// An earlier stub, which setup replaces.
    Outdated,
    /// A later stub than this binary carries, which setup leaves.
    Newer,
    /// A skill forager did not write.
    Foreign,
    /// A stub file that cannot be read.
    Unreadable,
}

/// What a command did to a target.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Installed,
    Updated,
    Unchanged,
    Replaced,
    /// Left as it was, because forager did not write it or it is newer.
    Left,
    Removed,
    /// Nothing to remove.
    Absent,
    /// The change failed; the target's `error` says why.
    Failed,
}

/// The outcome of `setup`, `status` or `remove`: one entry per target.
#[derive(Debug, Serialize)]
pub(crate) struct InstallReport {
    /// The version of the stub this binary carries.
    pub(crate) stub_version: u32,
    pub(crate) targets: Vec<TargetReport>,
    /// One notice per target the command left alone, saying what to do about it.
    #[serde(skip)]
    pub(crate) warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct TargetReport {
    pub(crate) agent: Agent,
    pub(crate) path: PathBuf,
    /// What the target held before the command.
    pub(crate) state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) action: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl InstallReport {
    /// The targets whose change failed.
    pub(crate) fn failures(&self) -> usize {
        self.targets
            .iter()
            .filter(|target| target.action == Some(Action::Failed))
            .count()
    }
}

/// A directory the targets resolve to, and whether it is one of the targets' own directories
/// rather than one only a link leads to.
struct Directory<'a> {
    path: &'a Path,
    managed: bool,
    /// The first target that resolves here, which a notice names.
    target: &'a Path,
}

/// What a command does with one directory.
enum Decision {
    /// Only report what it holds.
    Report,
    /// The change made, or why it failed.
    Change(io::Result<Action>),
    /// Leave it as it was, with a notice saying what to do about it.
    Leave(String),
}

/// Reports what each target holds.
pub(crate) fn status(targets: &[Target]) -> InstallReport {
    each_directory(targets, |_, _| Decision::Report)
}

/// Writes the stub to each target that is missing or outdated, and, with `force`, to each that
/// holds a skill forager did not write or a newer stub. A directory that only a link leads to is
/// never cleared, because forager cannot tell what else it belongs to.
pub(crate) fn setup(targets: &[Target], force: bool) -> InstallReport {
    each_directory(targets, |directory, state| {
        let path = directory.path;
        let target = directory.target.display();
        match state {
            State::Current => Decision::Change(Ok(Action::Unchanged)),
            State::Missing => Decision::Change(write_stub(path).map(|()| Action::Installed)),
            State::Outdated => Decision::Change(write_stub(path).map(|()| Action::Updated)),
            State::Newer | State::Foreign | State::Unreadable if force => {
                if directory.managed {
                    Decision::Change(
                        clear(path)
                            .and_then(|()| write_stub(path))
                            .map(|()| Action::Replaced),
                    )
                } else {
                    Decision::Leave(format!(
                        "{target} is a link to a directory outside the skill directories, which \
                         forager does not replace; remove the link and run `forager skill setup` \
                         again"
                    ))
                }
            }
            State::Newer => Decision::Leave(format!(
                "{target} holds a later stub than this forager carries; upgrade forager"
            )),
            State::Unreadable => Decision::Leave(format!(
                "{target} holds a skill file forager cannot read; run `forager skill setup \
                 --force` to replace it"
            )),
            State::Foreign => Decision::Leave(format!(
                "{target} holds a skill forager did not install; run `forager skill setup \
                 --force` to replace it"
            )),
        }
    })
}

/// Deletes each stub forager wrote, then each target link that the deletion left pointing at
/// nothing.
pub(crate) fn remove(targets: &[Target]) -> InstallReport {
    let report = each_directory(targets, |directory, state| match state {
        State::Missing => Decision::Change(Ok(Action::Absent)),
        State::Foreign | State::Unreadable => Decision::Leave(format!(
            "{} holds a skill forager did not install or cannot read, so it was left in place",
            directory.target.display()
        )),
        State::Current | State::Outdated | State::Newer => {
            Decision::Change(delete_stub(directory.path).map(|()| Action::Removed))
        }
    });
    for (target, reported) in targets.iter().zip(&report.targets) {
        if reported.action == Some(Action::Removed) && is_dangling_link(&target.path) {
            // A link that fails to go stays harmless: it points at nothing.
            let _ = remove_link(&target.path);
        }
    }
    report
}

/// Runs `act` once per directory the targets resolve to, in target order, and reports its
/// outcome for every target that resolves there. Every target is resolved before any acts, so
/// one target's change cannot move where another resolves to. A target link that points at
/// nothing resolves to where it leads when that is another target's own directory, so writing
/// there once serves both; any other such link stands for a directory of its own.
fn each_directory(
    targets: &[Target],
    mut act: impl FnMut(&Directory, State) -> Decision,
) -> InstallReport {
    let own = targets
        .iter()
        .map(|target| own_directory(&target.path))
        .collect::<Vec<_>>();
    let resolved = targets
        .iter()
        .map(|target| {
            dangling_destination(&target.path)
                .filter(|destination| own.contains(destination))
                .unwrap_or_else(|| resolve(&target.path))
        })
        .collect::<Vec<_>>();
    let mut reports: Vec<(TargetReport, Option<String>)> = Vec::new();
    for (index, (target, directory)) in targets.iter().zip(&resolved).enumerate() {
        let (report, notice) =
            if let Some(earlier) = resolved[..index].iter().position(|seen| seen == directory) {
                let (report, notice) = reports[earlier].clone();
                (
                    TargetReport {
                        agent: target.agent,
                        path: target.path.clone(),
                        ..report
                    },
                    notice,
                )
            } else {
                let (state, version) = inspect(directory);
                let decision = act(
                    &Directory {
                        path: directory,
                        managed: own.contains(directory),
                        target: &target.path,
                    },
                    state,
                );
                let (action, error, notice) = match decision {
                    Decision::Report => (None, None, None),
                    Decision::Change(Ok(action)) => (Some(action), None, None),
                    Decision::Change(Err(error)) => {
                        (Some(Action::Failed), Some(error.to_string()), None)
                    }
                    Decision::Leave(notice) => (Some(Action::Left), None, Some(notice)),
                };
                (
                    TargetReport {
                        agent: target.agent,
                        path: target.path.clone(),
                        state,
                        version,
                        action,
                        error,
                    },
                    notice,
                )
            };
        reports.push((report, notice));
    }
    let (reports, notices): (Vec<_>, Vec<_>) = reports.into_iter().unzip();
    InstallReport {
        stub_version: carried_version(),
        targets: reports,
        warnings: notices.into_iter().flatten().collect(),
    }
}

/// Where `path` is once the links leading to its parent are followed, without following `path`
/// itself when it is a link.
fn own_directory(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.to_owned(),
    }
}

/// The directory `path` names once every link on the way is followed; for a path that does not
/// exist, its nearest existing ancestor resolved, with the rest appended.
fn resolve(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut current = path;
    loop {
        if let Ok(resolved) = fs::canonicalize(current) {
            return rest
                .iter()
                .rev()
                .fold(resolved, |path, part| path.join(part));
        }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                current = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// Where `path` leads when it is a link that points at nothing, resolved as a path that does not
/// exist.
fn dangling_destination(path: &Path) -> Option<PathBuf> {
    if !is_dangling_link(path) {
        return None;
    }
    let destination = fs::read_link(path).ok()?;
    Some(resolve(&path.parent()?.join(destination)))
}

/// What `directory` holds, with the version of a stub found there.
fn inspect(directory: &Path) -> (State, Option<u32>) {
    match fs::read_to_string(directory.join(STUB_FILE)) {
        Ok(text) => match stub_version(&text) {
            None => (State::Foreign, None),
            Some(version) => {
                let state = match version.cmp(&carried_version()) {
                    Ordering::Less => State::Outdated,
                    Ordering::Equal => State::Current,
                    Ordering::Greater => State::Newer,
                };
                (state, Some(version))
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if directory.exists() {
                (State::Foreign, None)
            } else {
                (State::Missing, None)
            }
        }
        Err(_) => (State::Unreadable, None),
    }
}

/// The version in the front matter of a stub's `text`, or `None` when it carries none.
fn stub_version(text: &str) -> Option<u32> {
    let mut lines = text.lines();
    if lines.next()? != "---" {
        return None;
    }
    lines
        .take_while(|line| *line != "---")
        .find_map(|line| line.trim().strip_prefix(VERSION_KEY))
        .and_then(|value| value.trim().trim_matches('"').parse().ok())
}

fn carried_version() -> u32 {
    stub_version(STUB).expect("the embedded stub carries its version")
}

/// Writes the stub into `directory` through a temporary file, so an interrupted write leaves the
/// previous file whole.
fn write_stub(directory: &Path) -> io::Result<()> {
    if is_dangling_link(directory) {
        remove_link(directory)?;
    }
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(STUB.as_bytes())?;
    file.persist(directory.join(STUB_FILE))
        .map(drop)
        .map_err(|error| error.error)
}

/// Removes what `directory` holds, so a stub can take its place.
fn clear(directory: &Path) -> io::Result<()> {
    if fs::metadata(directory)?.is_dir() {
        fs::remove_dir_all(directory)
    } else {
        fs::remove_file(directory)
    }
}

/// Deletes the stub file and its directory, leaving the directory when it holds anything else.
fn delete_stub(directory: &Path) -> io::Result<()> {
    fs::remove_file(directory.join(STUB_FILE))?;
    match fs::remove_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        removed => removed,
    }
}

fn is_dangling_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
        && !path.exists()
}

/// Removes a link; a directory link on Windows goes with `remove_dir`.
fn remove_link(path: &Path) -> io::Result<()> {
    fs::remove_file(path).or_else(|_| fs::remove_dir(path))
}

#[cfg(test)]
#[path = "stub_tests.rs"]
mod tests;
