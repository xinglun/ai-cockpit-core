macro_rules! configured_publication_target {
    () => {
        "repository-revision"
    };
}
pub(crate) use configured_publication_target;

macro_rules! configured_publication_destination {
    () => {
        "configured-branch"
    };
}
pub(crate) use configured_publication_destination;
