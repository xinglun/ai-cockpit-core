pub(crate) const PROTECTED_PATH_FAMILIES: [&str; 5] = [
    ".ai/decisions/**",
    ".ai/work-items/**",
    ".ai/evidence/**",
    ".github/workflows/**",
    ".gitlab-ci.yml",
];

macro_rules! may_delegate_scope_path {
    ($concrete:expr, $granted:expr, $excluded:expr, $proven_disjoint:expr) => {
        $concrete && $granted && !$excluded && $proven_disjoint
    };
}
pub(crate) use may_delegate_scope_path;
