use super::*;

#[test]
fn linux_workspace_observer_reserves_all_slots_only_for_exclusive_targets() {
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
    let context = ExecutionContext {
        cargo: Path::new("cargo"),
        repository: Path::new("."),
        host: "x86_64-unknown-linux-gnu",
        release_source: None,
        #[cfg(target_os = "linux")]
        bin_observer_invocation: None,
        cargo_runner_config: "target.x86_64-unknown-linux-gnu.runner=[]",
        groups: &command_groups,
        workers: 3,
        test_threads: 1,
        timeout_seconds: 900,
    };
    for schedule in [
        TestGroupSchedule::Independent,
        TestGroupSchedule::FixedBatches,
    ] {
        let commands = execution_commands(&context, &BTreeSet::new(), schedule);
        for (command, (group, exclusive)) in commands.iter().zip(&groups) {
            assert_eq!(command.id, group.id);
            assert_eq!(command.resource_weight(), if *exclusive { 3 } else { 1 });
            assert_eq!(command.timeout_seconds(), 900);
            assert_eq!(command.args.last().unwrap(), "--test-threads=1");
        }
    }
}
