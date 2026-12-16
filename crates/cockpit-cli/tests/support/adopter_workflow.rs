const PUBLIC_DRIVER: &str =
    include_str!("../../../../tests/ci/gate-plan-artifact/src/verify_release_helper.rs");

fn job<'a>(workflow: &'a str, name: &str) -> &'a str {
    let header = format!("\n  {name}:\n");
    let (_, rest) = workflow.split_once(&header).expect(name);
    let stop = rest
        .match_indices("\n  ")
        .find(|(offset, _)| {
            rest[offset + 3..]
                .lines()
                .next()
                .and_then(|line| line.strip_suffix(':'))
                .is_some_and(|key| {
                    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
        })
        .map_or(rest.len(), |(offset, _)| offset);
    &rest[..stop]
}

fn ordered(mut text: &str, tokens: &[&str]) {
    for token in tokens {
        text = text
            .split_once(token)
            .unwrap_or_else(|| panic!("missing or out of order: {token}"))
            .1;
    }
}

pub fn assert_release_source_routes(workflow: &str) {
    for (name, role, operation) in [
        (
            "staged_adopter_acceptance",
            "staged_pair",
            "run-staged-pair",
        ),
        ("adopter_acceptance", "public_pair", "run-public-pair"),
    ] {
        let block = job(workflow, name);
        ordered(
            block,
            &[
                "ref: ${{ github.sha }}",
                "ref: ${{ (github.event_name == 'workflow_dispatch' && github.event.inputs.to_tag) || github.ref }}",
                "path: release-source",
            ],
        );
        if role == "staged_pair" {
            ordered(
                block,
                &[
                    "id: download_staged_driver",
                    "id: verify_staged_driver",
                    "id: install_staged_driver",
                    "id: staged_pair",
                ],
            );
        }
        let (_, block) = block.split_once(&format!("id: {role}\n")).expect(role);
        let step = block
            .split_once("\n      - ")
            .map_or(block, |(step, _)| step);
        assert!(
            step.contains("GH_TOKEN:"),
            "{name}: missing provider binding"
        );
        if role == "staged_pair" {
            assert!(step.contains(
                "RELEASE_VERIFY_WORKFLOW_CHECKOUT: ${{ needs.release_preflight.outputs.staged_driver_workflow_revision }}"
            ));
        }
        assert!(
            step.contains(operation),
            "{name}: missing Rust acceptance driver"
        );
    }

    let staged = PUBLIC_DRIVER
        .split_once("fn staged_command(")
        .unwrap()
        .1
        .split_once("\n}\n")
        .unwrap()
        .0;
    ordered(
        staged,
        &[
            "staged_adopter_acceptance",
            "staged_adopter_upgrade_acceptance",
            r#"Command::new(root.join("tools/cockpit-release"))"#,
            r#"args(["run-staged-acceptance", "--stage", contract])"#,
            r#".arg("--source-repo")"#,
            r#".arg(root.join("release-source"))"#,
        ],
    );
    let staged_pair = PUBLIC_DRIVER.split_once("fn run_staged_pair(").unwrap().1;
    ordered(
        staged_pair,
        &[
            "verified_workflow_release_helper(root)?",
            r#"command("install", "run", "INSTALL_RESUME_ACCEPTANCE")?"#,
            r#"command("upgrade", upgrade, "UPGRADE_RESUME_ACCEPTANCE")?"#,
        ],
    );
    assert!(PUBLIC_DRIVER.contains("public_acceptance_pair::launch(Path::new(&root))"));
    let public_pair =
        include_str!("../../../../tests/ci/gate-plan-artifact/src/public_acceptance_pair.rs");
    assert!(public_pair.contains(r#""public-install""#));
    assert!(public_pair.contains(r#""public-upgrade""#));

    let dispatch = PUBLIC_DRIVER
        .split_once("fn dispatch_public(")
        .expect("missing public acceptance dispatch")
        .1
        .split_once("\n}\n")
        .expect("missing end of public acceptance dispatch")
        .0;
    ordered(
        dispatch,
        &[
            r#"verify(&root, "x86_64-unknown-linux-gnu")?"#,
            r#"Command::new(root.join("tools/cockpit-release"))"#,
            "PublicAcceptance::Install =>",
            r#""adopter-acceptance","#,
            "PublicAcceptance::Upgrade =>",
            r#""adopter-upgrade-acceptance","#,
            r#".arg("--source-repo")"#,
            r#".arg(root.join("release-source"))"#,
            "command.exec()",
        ],
    );
    assert!(PUBLIC_DRIVER.contains("dispatch_public(Path::new(&root), PublicAcceptance::Install)"));
    assert!(PUBLIC_DRIVER.contains("dispatch_public(Path::new(&root), PublicAcceptance::Upgrade)"));

    let scoped = job(workflow, "staged_intel_candidate");
    ordered(
        scoped,
        &[
            "ref: ${{ needs.release_input_preflight.outputs.release_source_revision }}",
            "path: release-source",
            r#"cockpit-ci-release-close" scoped-macos-build"#,
            r#"cockpit-ci-release-close" scoped-macos-stage"#,
            r#"cockpit-ci-release-close" scoped-macos-staged-acceptance"#,
        ],
    );
    let scoped_driver = include_str!(
        "../../../../tests/ci/gate-plan-artifact/src/release_close/scoped_candidate.rs"
    );
    ordered(
        scoped_driver,
        &[
            "fn acceptance_commands(",
            r#"root.join("release-source")"#,
            r#""adopter-acceptance""#,
            r#""--source-repo""#,
            ".arg(&source)",
            r#""adopter-upgrade-acceptance""#,
            r#""--source-repo""#,
            ".arg(&source)",
        ],
    );
}

pub fn assert_public_helper_probe(workflow: &str, required_help: &[&str]) {
    assert!(workflow.contains("-- probe-post-release"));
    let (_, probe) = PUBLIC_DRIVER.split_once("fn probe_handoff(").unwrap();
    for token in required_help {
        assert!(
            probe.contains(token),
            "public helper probe must require {token}"
        );
    }
    assert!(probe.contains("check(Command::new(helper).args(arguments))?"));
}
