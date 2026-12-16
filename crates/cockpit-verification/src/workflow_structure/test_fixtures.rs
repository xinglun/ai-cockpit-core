use std::borrow::Cow;

pub(super) fn pattern<'a>(source: &str, lf: &'a str) -> Cow<'a, str> {
    if source.contains("\r\n") && lf.contains('\n') {
        Cow::Owned(lf.replace('\n', "\r\n"))
    } else {
        Cow::Borrowed(lf)
    }
}

pub(super) fn replace(source: &str, from: &str, to: &str) -> String {
    assert_ne!(from, to, "fixture mutation must change the source");
    let from = pattern(source, from);
    let to = pattern(source, to);
    assert!(source.contains(from.as_ref()), "fixture fragment: {from}");
    source.replacen(from.as_ref(), to.as_ref(), 1)
}

pub(super) fn for_each_line_ending(source: &str, mut check: impl FnMut(&str)) {
    let lf = source.replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    check(&lf);
    check(&crlf);
}

pub(super) fn replace_between(
    source: &str,
    start: &str,
    end: &str,
    from: &str,
    to: &str,
) -> String {
    let start = pattern(source, start);
    let end = pattern(source, end);
    let (before, body) = source
        .split_once(start.as_ref())
        .unwrap_or_else(|| panic!("missing fixture start: {start}"));
    let (body, after) = body
        .split_once(end.as_ref())
        .unwrap_or_else(|| panic!("missing fixture end: {end}"));
    format!("{before}{start}{}{end}{after}", replace(body, from, to))
}

#[test]
fn crlf_workflow_fixtures_keep_validators_and_multiline_mutations_effective() {
    use super::{
        check_ci_timeouts, check_mac_suite_configuration, check_release_timeouts,
        validate_release_manifest_wiring, validate_release_version_route,
        validate_required_hci_formal_wiring,
    };

    let crlf = |source: &str| source.replace("\r\n", "\n").replace('\n', "\r\n");
    let ci = crlf(include_str!("../../../../.github/workflows/ci.yml"));
    let release = crlf(include_str!("../../../../.github/workflows/release.yml"));
    let composite = crlf(include_str!(
        "../../../../.github/actions/hci-formal/action.yml"
    ));
    let ci_renamed = replace(&ci, "\njobs:\n", "\n'jobs':\n");
    let release_renamed = replace(&release, "\njobs:\n", "\n'jobs':\n");
    assert!(ci_renamed.contains("\r\n'jobs':\r\n"));
    assert!(release_renamed.contains("\r\n'jobs':\r\n"));
    assert_eq!(check_ci_timeouts(&ci_renamed), Ok(()));
    assert_eq!(check_mac_suite_configuration(&ci_renamed), Ok(()));
    assert_eq!(check_release_timeouts(&release_renamed), Ok(()));
    assert_eq!(
        validate_required_hci_formal_wiring(&ci_renamed, &release_renamed, &composite),
        Ok(())
    );
    assert_eq!(validate_release_manifest_wiring(&release_renamed), Ok(()));
    assert_eq!(validate_release_version_route(&release_renamed), Ok(()));

    let skipped_proof = replace(
        &ci_renamed,
        "name: Verify HCI governance proof and native test coverage\n",
        "name: Verify HCI governance proof and native test coverage\n        if: false\n",
    );
    assert!(
        validate_required_hci_formal_wiring(&skipped_proof, &release_renamed, &composite)
            .unwrap_err()
            .contains("field if")
    );
    let missing_artifact = replace(
        &release_renamed,
        "            target/release-quality-route.json\n",
        "",
    );
    assert!(
        validate_release_manifest_wiring(&missing_artifact)
            .unwrap_err()
            .contains("must carry target/release-quality-route.json")
    );
    let wrong_version_revision = replace(
        &release_renamed,
        "ref: ${{ github.workflow_sha }}\n          path: target/release-version-evidence-source",
        "ref: ${{ github.sha }}\n          path: target/release-version-evidence-source",
    );
    assert!(
        validate_release_version_route(&wrong_version_revision)
            .unwrap_err()
            .contains("github.workflow_sha")
    );
}
