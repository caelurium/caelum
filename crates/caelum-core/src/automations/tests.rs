use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

mod engine;
mod store;

pub(super) struct TempDirectory(tempfile::TempDir);

impl TempDirectory {
    pub fn new(label: &str) -> Self {
        Self(crate::test_support::storage_dir(label))
    }

    pub fn path(&self) -> &std::path::Path {
        self.0.path()
    }

    pub fn database(&self) -> PathBuf {
        self.path().join("automations.sqlite3")
    }
}

pub(super) fn wait_until(label: &str, timeout: Duration, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {label}");
}
