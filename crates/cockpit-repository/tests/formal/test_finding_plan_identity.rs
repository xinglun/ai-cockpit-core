#[path = "../support/test_finding_plan_identity_fields.rs"]
mod identity_fields;
use identity_fields::exact_plan_fields;
use vstd::prelude::*;
macro_rules! exact_spec_eq { ($a:expr,$b:expr) => { spec_eq($a,$b) }; }
verus! {
    ghost struct FindingData { path:Seq<u8>, finding_code:Seq<u8>, diff_digest:Seq<u8> }
    ghost struct PlanData { schema_version:u32, repository_id:Seq<u8>, work_item_id:Seq<u8>, contract_digest:Seq<u8>, base_revision:Seq<u8>, candidate_head:Seq<u8>, source_digest:Seq<u8>, diff_digest:Seq<u8>, scanner_digest:Seq<u8>, findings:Seq<FindingData>, ineligible_paths:Seq<Seq<u8>> }
    spec fn finding(n:u8)->FindingData { FindingData { path:seq![n], finding_code:seq![n], diff_digest:seq![n] } }
    spec fn exact_plan(a:PlanData,b:PlanData)->bool { exact_plan_fields!(exact_spec_eq,a,b) }
    proof fn plan_field_equality_iff_structural_identity(a:PlanData,b:PlanData)
        ensures exact_plan(a,b) <==> a==b,
    { }
    proof fn identical_fields_are_equal(a:PlanData) { plan_field_equality_iff_structural_identity(a,a); assert(exact_plan(a,a)); }
    spec fn base()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }

    spec fn changed_schema_version()->PlanData { PlanData { schema_version: 2, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_schema_version()
        ensures !exact_plan(base(), changed_schema_version()),
    {
        let a=base(); let b=changed_schema_version();
        assert(a.schema_version != b.schema_version);
        assert(a.schema_version != b.schema_version);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative)]
    proof fn schema_version_substitution_cannot_equal() {
        rejects_schema_version();
        assert(exact_plan(base(),changed_schema_version()));
    }

    spec fn changed_repository_id()->PlanData { PlanData { schema_version: 1, repository_id: seq![99u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_repository_id()
        ensures !exact_plan(base(), changed_repository_id()),
    {
        let a=base(); let b=changed_repository_id();
        assert(a.repository_id[0] != b.repository_id[0]);
        assert(a.repository_id != b.repository_id);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_repository_id)]
    proof fn repository_id_substitution_cannot_equal() {
        rejects_repository_id();
        assert(exact_plan(base(),changed_repository_id()));
    }

    spec fn changed_work_item_id()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![99u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_work_item_id()
        ensures !exact_plan(base(), changed_work_item_id()),
    {
        let a=base(); let b=changed_work_item_id();
        assert(a.work_item_id[0] != b.work_item_id[0]);
        assert(a.work_item_id != b.work_item_id);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_work_item_id)]
    proof fn work_item_id_substitution_cannot_equal() {
        rejects_work_item_id();
        assert(exact_plan(base(),changed_work_item_id()));
    }

    spec fn changed_contract_digest()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![99u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_contract_digest()
        ensures !exact_plan(base(), changed_contract_digest()),
    {
        let a=base(); let b=changed_contract_digest();
        assert(a.contract_digest[0] != b.contract_digest[0]);
        assert(a.contract_digest != b.contract_digest);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_contract_digest)]
    proof fn contract_digest_substitution_cannot_equal() {
        rejects_contract_digest();
        assert(exact_plan(base(),changed_contract_digest()));
    }

    spec fn changed_base_revision()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![99u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_base_revision()
        ensures !exact_plan(base(), changed_base_revision()),
    {
        let a=base(); let b=changed_base_revision();
        assert(a.base_revision[0] != b.base_revision[0]);
        assert(a.base_revision != b.base_revision);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_base_revision)]
    proof fn base_revision_substitution_cannot_equal() {
        rejects_base_revision();
        assert(exact_plan(base(),changed_base_revision()));
    }

    spec fn changed_candidate_head()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![99u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_candidate_head()
        ensures !exact_plan(base(), changed_candidate_head()),
    {
        let a=base(); let b=changed_candidate_head();
        assert(a.candidate_head[0] != b.candidate_head[0]);
        assert(a.candidate_head != b.candidate_head);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_candidate_head)]
    proof fn candidate_head_substitution_cannot_equal() {
        rejects_candidate_head();
        assert(exact_plan(base(),changed_candidate_head()));
    }

    spec fn changed_source_digest()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![99u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_source_digest()
        ensures !exact_plan(base(), changed_source_digest()),
    {
        let a=base(); let b=changed_source_digest();
        assert(a.source_digest[0] != b.source_digest[0]);
        assert(a.source_digest != b.source_digest);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_source_digest)]
    proof fn source_digest_substitution_cannot_equal() {
        rejects_source_digest();
        assert(exact_plan(base(),changed_source_digest()));
    }

    spec fn changed_diff_digest()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![99u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_diff_digest()
        ensures !exact_plan(base(), changed_diff_digest()),
    {
        let a=base(); let b=changed_diff_digest();
        assert(a.diff_digest[0] != b.diff_digest[0]);
        assert(a.diff_digest != b.diff_digest);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_diff_digest)]
    proof fn diff_digest_substitution_cannot_equal() {
        rejects_diff_digest();
        assert(exact_plan(base(),changed_diff_digest()));
    }

    spec fn changed_scanner_digest()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![99u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_scanner_digest()
        ensures !exact_plan(base(), changed_scanner_digest()),
    {
        let a=base(); let b=changed_scanner_digest();
        assert(a.scanner_digest[0] != b.scanner_digest[0]);
        assert(a.scanner_digest != b.scanner_digest);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_scanner_digest)]
    proof fn scanner_digest_substitution_cannot_equal() {
        rejects_scanner_digest();
        assert(exact_plan(base(),changed_scanner_digest()));
    }

    spec fn changed_findings()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(2),finding(1)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_findings()
        ensures !exact_plan(base(), changed_findings()),
    {
        let a=base(); let b=changed_findings();
        assert(a.findings[0].path[0] != b.findings[0].path[0]);
        assert(a.findings != b.findings);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_findings)]
    proof fn findings_substitution_cannot_equal() {
        rejects_findings();
        assert(exact_plan(base(),changed_findings()));
    }

    spec fn changed_ineligible_paths()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![2u8],seq![1u8]] } }
    proof fn rejects_ineligible_paths()
        ensures !exact_plan(base(), changed_ineligible_paths()),
    {
        let a=base(); let b=changed_ineligible_paths();
        assert(a.ineligible_paths[0][0] != b.ineligible_paths[0][0]);
        assert(a.ineligible_paths != b.ineligible_paths);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_ineligible_paths)]
    proof fn ineligible_paths_substitution_cannot_equal() {
        rejects_ineligible_paths();
        assert(exact_plan(base(),changed_ineligible_paths()));
    }

    spec fn changed_finding_length()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_finding_length()
        ensures !exact_plan(base(), changed_finding_length()),
    {
        let a=base(); let b=changed_finding_length();
        assert(a.findings.len() != b.findings.len());
        assert(a.findings != b.findings);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_finding_length)]
    proof fn finding_length_substitution_cannot_equal() {
        rejects_finding_length();
        assert(exact_plan(base(),changed_finding_length()));
    }

    spec fn changed_finding_path()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![FindingData { path:seq![3u8], finding_code:seq![1u8], diff_digest:seq![1u8] },finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_finding_path()
        ensures !exact_plan(base(), changed_finding_path()),
    {
        let a=base(); let b=changed_finding_path();
        assert(a.findings[0].path[0] != b.findings[0].path[0]);
        assert(a.findings != b.findings);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_finding_path)]
    proof fn finding_path_substitution_cannot_equal() {
        rejects_finding_path();
        assert(exact_plan(base(),changed_finding_path()));
    }

    spec fn changed_finding_code()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![FindingData { path:seq![1u8], finding_code:seq![3u8], diff_digest:seq![1u8] },finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_finding_code()
        ensures !exact_plan(base(), changed_finding_code()),
    {
        let a=base(); let b=changed_finding_code();
        assert(a.findings[0].finding_code[0] != b.findings[0].finding_code[0]);
        assert(a.findings != b.findings);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_finding_code)]
    proof fn finding_code_substitution_cannot_equal() {
        rejects_finding_code();
        assert(exact_plan(base(),changed_finding_code()));
    }

    spec fn changed_finding_digest()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![FindingData { path:seq![1u8], finding_code:seq![1u8], diff_digest:seq![3u8] },finding(2)], ineligible_paths: seq![seq![1u8],seq![2u8]] } }
    proof fn rejects_finding_digest()
        ensures !exact_plan(base(), changed_finding_digest()),
    {
        let a=base(); let b=changed_finding_digest();
        assert(a.findings[0].diff_digest[0] != b.findings[0].diff_digest[0]);
        assert(a.findings != b.findings);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_finding_digest)]
    proof fn finding_digest_substitution_cannot_equal() {
        rejects_finding_digest();
        assert(exact_plan(base(),changed_finding_digest()));
    }

    spec fn changed_ineligible_length()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![1u8]] } }
    proof fn rejects_ineligible_length()
        ensures !exact_plan(base(), changed_ineligible_length()),
    {
        let a=base(); let b=changed_ineligible_length();
        assert(a.ineligible_paths.len() != b.ineligible_paths.len());
        assert(a.ineligible_paths != b.ineligible_paths);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_ineligible_length)]
    proof fn ineligible_length_substitution_cannot_equal() {
        rejects_ineligible_length();
        assert(exact_plan(base(),changed_ineligible_length()));
    }

    spec fn changed_ineligible_content()->PlanData { PlanData { schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8], contract_digest: seq![3u8], base_revision: seq![4u8], candidate_head: seq![5u8], source_digest: seq![6u8], diff_digest: seq![7u8], scanner_digest: seq![8u8], findings: seq![finding(1),finding(2)], ineligible_paths: seq![seq![3u8],seq![2u8]] } }
    proof fn rejects_ineligible_content()
        ensures !exact_plan(base(), changed_ineligible_content()),
    {
        let a=base(); let b=changed_ineligible_content();
        assert(a.ineligible_paths[0][0] != b.ineligible_paths[0][0]);
        assert(a.ineligible_paths != b.ineligible_paths);
        assert(a!=b);
        plan_field_equality_iff_structural_identity(a,b);
        assert(!exact_plan(a,b));
    }
    #[cfg(cockpit_verus_negative_test_finding_plan_identity_ineligible_content)]
    proof fn ineligible_content_substitution_cannot_equal() {
        rejects_ineligible_content();
        assert(exact_plan(base(),changed_ineligible_content()));
    }
}
