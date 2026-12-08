use std::ffi::OsString;
use std::fs;
use std::path::Path;

use super::*;

fn target(agent: Agent, path: &Path) -> Target {
    Target {
        agent,
        path: path.to_owned(),
    }
}

/// A skill directory at `path` holding `stub` as its stub file.
fn holding(path: &Path, stub: impl AsRef<[u8]>) {
    fs::create_dir_all(path).expect("create a skill directory");
    fs::write(path.join(STUB_FILE), stub).expect("write a skill file");
}

/// The embedded stub with its version changed to `version`.
fn stub_of_version(version: u32) -> String {
    let current = format!("{VERSION_KEY} \"{}\"", carried_version());
    assert!(
        STUB.contains(&current),
        "the stub writes its version as {current}"
    );
    STUB.replace(&current, &format!("{VERSION_KEY} \"{version}\""))
}

fn states(report: &InstallReport) -> Vec<(State, Option<Action>)> {
    report
        .targets
        .iter()
        .map(|target| (target.state, target.action))
        .collect()
}

#[test]
fn a_front_matter_without_the_version_carries_none() {
    assert_eq!(
        [
            stub_version("---\nname: forager\n---\n# forager\n"),
            stub_version("# forager\nforager-stub-version: \"1\"\n"),
            stub_version("---\r\nmetadata:\r\n  forager-stub-version: \"7\"\r\n---\r\n"),
        ],
        [None, None, Some(7)]
    );
}

#[test]
fn setup_installs_the_stub_bytes_into_every_missing_target_and_a_second_run_changes_nothing() {
    let home = tempfile::tempdir().expect("a home");
    let targets = [
        target(
            Agent::ClaudeCode,
            &home.path().join("claude/skills/forager"),
        ),
        target(Agent::Agents, &home.path().join("agents/skills/forager")),
    ];

    let first = setup(&targets, false);
    let second = setup(&targets, false);

    assert_eq!(
        (
            states(&first),
            states(&second),
            targets
                .iter()
                .map(|target| fs::read_to_string(target.path.join(STUB_FILE)).ok())
                .collect::<Vec<_>>(),
        ),
        (
            vec![(State::Missing, Some(Action::Installed)); 2],
            vec![(State::Current, Some(Action::Unchanged)); 2],
            vec![Some(STUB.to_owned()); 2],
        )
    );
}

#[test]
fn status_tells_missing_current_outdated_newer_foreign_and_unreadable_apart() {
    let home = tempfile::tempdir().expect("a home");
    let path = |name: &str| home.path().join(name).join("forager");
    holding(&path("current"), STUB);
    holding(&path("outdated"), stub_of_version(carried_version() - 1));
    holding(&path("newer"), stub_of_version(carried_version() + 1));
    holding(
        &path("foreign"),
        "---\nname: forager\n---\n# the full skill\n",
    );
    holding(&path("unreadable"), [0xff, 0xfe, 0x00]);
    let names = [
        "missing",
        "current",
        "outdated",
        "newer",
        "foreign",
        "unreadable",
    ];
    let targets = names.map(|name| target(Agent::Agents, &path(name)));

    assert_eq!(
        states(&status(&targets)),
        [
            State::Missing,
            State::Current,
            State::Outdated,
            State::Newer,
            State::Foreign,
            State::Unreadable,
        ]
        .map(|state| (state, None))
    );
}

#[test]
fn setup_updates_an_outdated_stub_and_leaves_a_newer_stub_and_a_foreign_skill_with_a_warning() {
    let home = tempfile::tempdir().expect("a home");
    let path = |name: &str| home.path().join(name).join("forager");
    let newer = stub_of_version(carried_version() + 1);
    holding(&path("outdated"), stub_of_version(carried_version() - 1));
    holding(&path("newer"), &newer);
    holding(&path("foreign"), "# the full skill\n");
    fs::write(path("foreign").join("reference.md"), "kept").expect("write a foreign file");
    let targets = ["outdated", "newer", "foreign"].map(|name| target(Agent::Agents, &path(name)));

    let report = setup(&targets, false);

    assert_eq!(
        (
            states(&report),
            report.warnings.len(),
            ["outdated", "newer", "foreign"]
                .map(|name| fs::read_to_string(path(name).join(STUB_FILE)).ok()),
            path("foreign").join("reference.md").exists(),
        ),
        (
            vec![
                (State::Outdated, Some(Action::Updated)),
                (State::Newer, Some(Action::Left)),
                (State::Foreign, Some(Action::Left)),
            ],
            2,
            [
                Some(STUB.to_owned()),
                Some(newer),
                Some("# the full skill\n".to_owned())
            ],
            true,
        )
    );
}

#[test]
fn setup_with_force_replaces_a_foreign_skill_with_the_stub_alone() {
    let home = tempfile::tempdir().expect("a home");
    let skill = home.path().join("forager");
    holding(&skill, "# the full skill\n");
    fs::create_dir_all(skill.join("references")).expect("create a foreign directory");
    fs::write(skill.join("references/a.md"), "old").expect("write a foreign file");

    let report = setup(&[target(Agent::Agents, &skill)], true);

    assert_eq!(
        (
            states(&report),
            fs::read_dir(&skill)
                .expect("read the skill directory")
                .map(|entry| entry.expect("an entry").file_name())
                .collect::<Vec<_>>(),
            fs::read_to_string(skill.join(STUB_FILE)).ok(),
        ),
        (
            vec![(State::Foreign, Some(Action::Replaced))],
            vec![OsString::from(STUB_FILE)],
            Some(STUB.to_owned()),
        )
    );
}

#[test]
fn remove_deletes_only_a_stub_forager_wrote() {
    let home = tempfile::tempdir().expect("a home");
    let path = |name: &str| home.path().join(name).join("forager");
    holding(&path("stub"), stub_of_version(carried_version() - 1));
    holding(&path("foreign"), "# the full skill\n");
    let targets = ["stub", "foreign", "missing"].map(|name| target(Agent::Agents, &path(name)));

    let report = remove(&targets);

    assert_eq!(
        (
            states(&report),
            ["stub", "foreign"].map(|name| path(name).exists()),
        ),
        (
            vec![
                (State::Outdated, Some(Action::Removed)),
                (State::Foreign, Some(Action::Left)),
                (State::Missing, Some(Action::Absent)),
            ],
            [false, true],
        )
    );
}

#[test]
fn a_change_that_fails_is_reported_on_its_target() {
    let home = tempfile::tempdir().expect("a home");
    let blocker = home.path().join("skills");
    fs::write(&blocker, "a file where the skills directory should be").expect("write a file");

    let report = setup(&[target(Agent::Agents, &blocker.join("forager"))], true);

    assert_eq!(
        (
            report.failures(),
            report.targets[0].error.is_some(),
            report.targets[0].action,
        ),
        (1, true, Some(Action::Failed))
    );
}

#[cfg(unix)]
#[test]
fn two_targets_that_resolve_to_one_directory_are_written_once_and_removed_with_their_link() {
    let home = tempfile::tempdir().expect("a home");
    let shared = home.path().join("agents/skills/forager");
    let linked = home.path().join("claude/skills/forager");
    fs::create_dir_all(&shared).expect("create the shared directory");
    fs::create_dir_all(linked.parent().expect("a parent")).expect("create the linking directory");
    std::os::unix::fs::symlink(&shared, &linked).expect("link the Claude Code skill");
    // The link comes second, so the first target's change would move where it resolves to if
    // targets were resolved one at a time.
    let targets = [
        target(Agent::Agents, &shared),
        target(Agent::ClaudeCode, &linked),
    ];
    holding(&shared, "# the full skill\n");

    let forced = setup(&targets, true);
    let installed = fs::read_to_string(shared.join(STUB_FILE)).ok();
    let removed = remove(&targets);

    assert_eq!(
        (
            states(&forced),
            installed,
            states(&removed),
            fs::symlink_metadata(&linked).is_ok(),
            shared.exists(),
        ),
        (
            vec![(State::Foreign, Some(Action::Replaced)); 2],
            Some(STUB.to_owned()),
            vec![(State::Current, Some(Action::Removed)); 2],
            false,
            false,
        )
    );
}

#[test]
fn the_targets_follow_the_home_and_the_claude_code_configuration_directory() {
    let home = std::env::temp_dir().join("home");
    let claude = std::env::temp_dir().join("claude-config");
    let environment = |claude_config: Option<&Path>| {
        let home = home.clone();
        let claude_config = claude_config.map(Path::to_owned);
        move |name: &str| match name {
            HOME_VARIABLE => Some(home.clone().into_os_string()),
            CLAUDE_CONFIG_VARIABLE => claude_config.clone().map(PathBuf::into_os_string),
            _ => None,
        }
    };
    let paths = |targets: Vec<Target>| {
        targets
            .into_iter()
            .map(|target| (target.agent, target.path))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        (
            targets(environment(None)).map(paths).ok(),
            targets(environment(Some(&claude))).map(paths).ok(),
        ),
        (
            Some(vec![
                (Agent::ClaudeCode, home.join(".claude/skills/forager")),
                (Agent::Agents, home.join(".agents/skills/forager")),
            ]),
            Some(vec![
                (Agent::ClaudeCode, claude.join("skills/forager")),
                (Agent::Agents, home.join(".agents/skills/forager")),
            ]),
        )
    );
}

#[test]
fn an_unset_or_relative_home_is_an_error_naming_its_variable() {
    let unset = targets(|_| None).map_err(|error| error.to_string());
    let relative = targets(|name| (name == HOME_VARIABLE).then(|| OsString::from("home")))
        .map_err(|error| error.to_string());

    assert_eq!(
        (unset, relative),
        (
            Err(format!(
                "cannot find the agent skill directories: set {HOME_VARIABLE} to an absolute path"
            )),
            Err(format!(
                "cannot find the agent skill directories: set {HOME_VARIABLE} to an absolute path"
            )),
        )
    );
}

#[cfg(unix)]
#[test]
fn setup_with_force_leaves_a_skill_whose_link_leads_outside_the_skill_directories() {
    let home = tempfile::tempdir().expect("a home");
    let checkout = home.path().join("checkout/forager");
    let linked = home.path().join("claude/skills/forager");
    holding(&checkout, "# the full skill\n");
    fs::create_dir_all(linked.parent().expect("a parent")).expect("create the skills directory");
    std::os::unix::fs::symlink(&checkout, &linked).expect("link the skill to the checkout");

    let report = setup(&[target(Agent::ClaudeCode, &linked)], true);

    assert_eq!(
        (
            states(&report),
            report.warnings.len(),
            fs::read_to_string(checkout.join(STUB_FILE)).ok(),
        ),
        (
            vec![(State::Foreign, Some(Action::Left))],
            1,
            Some("# the full skill\n".to_owned()),
        )
    );
}

#[test]
fn remove_reports_a_skill_it_left_without_sending_the_user_to_install() {
    let home = tempfile::tempdir().expect("a home");
    let skill = home.path().join("forager");
    holding(&skill, "# the full skill\n");

    let report = remove(&[target(Agent::Agents, &skill)]);

    assert_eq!(
        report
            .warnings
            .iter()
            .map(|warning| warning.contains("setup"))
            .collect::<Vec<_>>(),
        [false]
    );
}

#[cfg(unix)]
#[test]
fn remove_keeps_a_target_link_that_pointed_at_nothing_before_it_ran() {
    let home = tempfile::tempdir().expect("a home");
    let linked = home.path().join("claude/skills/forager");
    fs::create_dir_all(linked.parent().expect("a parent")).expect("create the skills directory");
    std::os::unix::fs::symlink(home.path().join("gone"), &linked).expect("link to nothing");

    let report = remove(&[target(Agent::ClaudeCode, &linked)]);

    assert_eq!(
        (states(&report), fs::symlink_metadata(&linked).is_ok()),
        (vec![(State::Missing, Some(Action::Absent))], true)
    );
}

#[cfg(unix)]
#[test]
fn setup_writes_once_through_a_target_link_to_another_target_directory_that_is_gone() {
    let home = tempfile::tempdir().expect("a home");
    let shared = home.path().join("agents/skills/forager");
    let linked = home.path().join("claude/skills/forager");
    fs::create_dir_all(linked.parent().expect("a parent")).expect("create the skills directory");
    std::os::unix::fs::symlink(&shared, &linked).expect("link to the shared directory");
    let targets = [
        target(Agent::ClaudeCode, &linked),
        target(Agent::Agents, &shared),
    ];

    let report = setup(&targets, false);

    assert_eq!(
        (
            states(&report),
            fs::symlink_metadata(&linked)
                .map(|metadata| metadata.file_type().is_symlink())
                .ok(),
            fs::read_to_string(shared.join(STUB_FILE)).ok(),
        ),
        (
            vec![(State::Missing, Some(Action::Installed)); 2],
            Some(true),
            Some(STUB.to_owned()),
        )
    );
}

#[cfg(unix)]
#[test]
fn setup_replaces_a_target_link_to_nothing_outside_the_skill_directories_with_the_stub() {
    let home = tempfile::tempdir().expect("a home");
    let gone = home.path().join("checkout/forager");
    let linked = home.path().join("claude/skills/forager");
    fs::create_dir_all(linked.parent().expect("a parent")).expect("create the skills directory");
    std::os::unix::fs::symlink(&gone, &linked).expect("link to nothing");

    let report = setup(&[target(Agent::ClaudeCode, &linked)], false);

    assert_eq!(
        (
            states(&report),
            fs::symlink_metadata(&linked)
                .map(|metadata| metadata.file_type().is_dir())
                .ok(),
            fs::read_to_string(linked.join(STUB_FILE)).ok(),
            gone.exists(),
        ),
        (
            vec![(State::Missing, Some(Action::Installed))],
            Some(true),
            Some(STUB.to_owned()),
            false,
        )
    );
}

#[cfg(unix)]
#[test]
fn two_targets_linked_to_one_foreign_skill_get_one_warning_and_an_entry_each() {
    let home = tempfile::tempdir().expect("a home");
    let checkout = home.path().join("checkout/forager");
    holding(&checkout, "# the full skill\n");
    let targets = ["claude", "agents"].map(|name| {
        let linked = home.path().join(name).join("skills/forager");
        fs::create_dir_all(linked.parent().expect("a parent")).expect("create a skills directory");
        std::os::unix::fs::symlink(&checkout, &linked).expect("link the skill to the checkout");
        target(Agent::Agents, &linked)
    });

    let set_up = setup(&targets, false);
    let removed = remove(&targets);

    assert_eq!(
        (
            states(&set_up),
            set_up.warnings.len(),
            states(&removed),
            removed.warnings.len(),
        ),
        (
            vec![(State::Foreign, Some(Action::Left)); 2],
            1,
            vec![(State::Foreign, Some(Action::Left)); 2],
            1,
        )
    );
}
