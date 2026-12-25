use super::*;

#[test]
fn native_workspace_observer_reserves_all_slots_only_for_exclusive_targets() {
    let groups = [
        ("collaboration_scenario_matrix", true),
        ("cockpit_verification", true),
        ("composition", true),
        ("collaboration_admission", true),
        ("contract_amendment_processes", false),
        ("repository_prechecks_regression", false),
    ]
    .map(|(name, exclusive)| {
        (
            TestGroup {
                id: name.into(),
                package: "fixture".into(),
                kind: "test".into(),
                name: name.into(),
                args: vec!["--test".into(), name.into()],
            },
            exclusive,
        )
    });
    let command_groups = groups.clone().map(|(group, _)| group);
    for host in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        let context = ExecutionContext {
            cargo: Path::new("cargo"),
            repository: Path::new("."),
            host,
            cargo_runner_config: "fixture",
            groups: &command_groups,
            workers: 3,
            test_threads: 4,
            timeout_seconds: 900,
        };
        for schedule in [
            TestGroupSchedule::Independent,
            TestGroupSchedule::FixedBatches,
        ] {
            let commands = execution_commands(&context, &BTreeSet::new(), schedule).unwrap();
            for (command, (group, exclusive)) in commands.iter().zip(&groups) {
                let expected = if *exclusive { (1, 3) } else { (4, 1) };
                assert_eq!(
                    workspace_group_admission(&context, group),
                    expected,
                    "{host} {}",
                    group.name
                );
                assert_eq!(command.id, group.id);
                assert_eq!(
                    command.resource_weight(),
                    expected.1,
                    "{host} {}",
                    group.name
                );
                assert_eq!(command.timeout_seconds(), 900);
                assert_eq!(
                    command.args.last().unwrap(),
                    &format!("--test-threads={}", expected.0)
                );
            }
        }
    }
}
