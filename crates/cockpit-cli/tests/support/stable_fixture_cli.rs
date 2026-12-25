use crate::pinned_fixture_cli;
use std::cell::RefCell;

thread_local! {
    pub(crate) static FIXTURE: RefCell<Option<(tempfile::TempDir, String)>> =
        const { RefCell::new(None) };
}

pub(crate) fn path() -> String {
    FIXTURE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let (_, binary) = slot.get_or_insert_with(|| {
            let directory = tempfile::tempdir().expect("private fixture executable directory");
            let binary = pinned_fixture_cli::pin_fixture_cli(directory.path());
            (directory, binary)
        });
        binary.clone()
    })
}
