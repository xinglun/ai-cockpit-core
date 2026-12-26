// A link may not carry a program across the repository boundary. The one
// exception is a repository path that leads to a tool the operator has already
// installed, such as a virtual environment interpreter.
macro_rules! executable_link_admitted {
    ($declared_inside:expr, $target_inside:expr, $target_installed:expr $(,)?) => {
        $declared_inside == $target_inside || ($declared_inside && $target_installed)
    };
}

pub(crate) use executable_link_admitted;
