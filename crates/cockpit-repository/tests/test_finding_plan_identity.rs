#[path = "support/test_finding_plan_identity_fields.rs"]
mod identity_fields;
use identity_fields::exact_plan_fields;
macro_rules! native_eq {
    ($a:expr,$b:expr) => {
        $a == $b
    };
}
use cockpit_core::Digest;
use cockpit_repository::{TestFindingItem, TestFindingPlan};
fn d(s: &str) -> Digest {
    Digest::sha256_bytes(s.as_bytes())
}
fn base() -> TestFindingPlan {
    TestFindingPlan {
        schema_version: 1,
        repository_id: "repo".into(),
        work_item_id: "WI-1".into(),
        contract_digest: d("contract"),
        base_revision: "base".into(),
        candidate_head: "head".into(),
        source_digest: d("source"),
        diff_digest: d("diff"),
        scanner_digest: d("scanner"),
        findings: vec![
            TestFindingItem {
                path: "a".into(),
                finding_code: "f".into(),
                diff_digest: d("a"),
            },
            TestFindingItem {
                path: "b".into(),
                finding_code: "g".into(),
                diff_digest: d("b"),
            },
        ],
        ineligible_paths: vec!["x".into(), "y".into()],
    }
}
fn assert_exact_type_shape(plan: &TestFindingPlan) {
    let TestFindingPlan {
        schema_version,
        repository_id,
        work_item_id,
        contract_digest,
        base_revision,
        candidate_head,
        source_digest,
        diff_digest,
        scanner_digest,
        findings,
        ineligible_paths,
    } = plan;
    let _: &u32 = schema_version;
    let _: &String = repository_id;
    let _: &String = work_item_id;
    let _: &Digest = contract_digest;
    let _: &String = base_revision;
    let _: &String = candidate_head;
    let _: &Digest = source_digest;
    let _: &Digest = diff_digest;
    let _: &Digest = scanner_digest;
    let _: &Vec<TestFindingItem> = findings;
    let _: &Vec<String> = ineligible_paths;
    for item in findings {
        let TestFindingItem {
            path,
            finding_code,
            diff_digest,
        } = item;
        let _: &String = path;
        let _: &String = finding_code;
        let _: &Digest = diff_digest;
    }
}
fn check(a: &TestFindingPlan, b: &TestFindingPlan, case: &str) {
    assert_eq!(exact_plan_fields!(native_eq, a, b), a == b, "{case}");
}
#[test]
fn exact_identity_matches_actual_derived_eq_for_every_struct_field() {
    let a = base();
    assert_exact_type_shape(&a);
    let mut cases: Vec<(&str, TestFindingPlan)> = vec![("identical", a.clone())];
    let mut b = a.clone();
    b.schema_version += 1;
    cases.push(("schema", b));
    let mut b = a.clone();
    b.repository_id.push(' ');
    cases.push(("repository whitespace", b));
    let mut b = a.clone();
    b.work_item_id.push('日');
    cases.push(("work item unicode", b));
    let mut b = a.clone();
    b.contract_digest = d("Contract");
    cases.push(("contract case", b));
    let mut b = a.clone();
    b.base_revision.push('x');
    cases.push(("base", b));
    let mut b = a.clone();
    b.candidate_head.push('x');
    cases.push(("candidate", b));
    let mut b = a.clone();
    b.source_digest = d("source2");
    cases.push(("source", b));
    let mut b = a.clone();
    b.diff_digest = d("diff2");
    cases.push(("diff", b));
    let mut b = a.clone();
    b.scanner_digest = d("scanner2");
    cases.push(("scanner", b));
    let mut b = a.clone();
    b.findings[0].path.push('/');
    cases.push(("finding path", b));
    let mut b = a.clone();
    b.findings[0].finding_code.push('x');
    cases.push(("finding code", b));
    let mut b = a.clone();
    b.findings[0].diff_digest = d("changed");
    cases.push(("finding digest", b));
    let mut b = a.clone();
    b.findings.swap(0, 1);
    cases.push(("finding order", b));
    let mut b = a.clone();
    b.findings.pop();
    cases.push(("finding length", b));
    let mut b = a.clone();
    b.ineligible_paths[0].push(' ');
    cases.push(("path content", b));
    let mut b = a.clone();
    b.ineligible_paths.swap(0, 1);
    cases.push(("path order", b));
    let mut b = a.clone();
    b.ineligible_paths.pop();
    cases.push(("path length", b));
    for (case, b) in &cases {
        check(&a, b, case);
        check(b, &a, case);
    }
    for (name, a) in &cases {
        for (_, b) in &cases {
            check(a, b, name);
        }
    }
    println!(
        "native plan_eq parity: {} directional+cross comparisons",
        cases.len() * 2 + cases.len() * cases.len()
    );
}
