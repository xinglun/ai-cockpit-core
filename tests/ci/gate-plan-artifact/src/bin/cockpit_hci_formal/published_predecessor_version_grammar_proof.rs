use super::ProofRegistration;

pub(super) const PUBLISHED_PREDECESSOR_VERSION_GRAMMAR: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-release/tests/formal/published_predecessor_version_grammar.rs",
    positive: "published_predecessor_version_grammar::version",
    negative: "published_predecessor_version_grammar::nonliteral_prefix_cannot_be_a_version",
    assertion: "assert(result.is_some())",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-release/src/published_predecessor/mod.rs",
    "crates/cockpit-release/src/published_predecessor/version_rule.rs",
    "crates/cockpit-release/src/published_predecessor/version_parser.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "publishedPredecessorVersionGrammar",
    &PUBLISHED_PREDECESSOR_VERSION_GRAMMAR,
    INPUTS,
);
