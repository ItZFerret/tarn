//! Helpers shared by the unit tests.

use std::path::PathBuf;
use std::{env, fs, process};

/// A scratch folder under the system temp directory that is deleted when the
/// value is dropped.
pub(crate) struct TempDir {
    root: PathBuf,
}

impl TempDir {
    /// Creates an empty folder. `name` must be unique among the tests, which
    /// run in parallel.
    pub(crate) fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("tarn-asset-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create the test folder");
        Self { root }
    }

    /// The path of `relative` inside the folder.
    pub(crate) fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Writes a file, creating its parent folders, and returns its path.
    pub(crate) fn write(&self, relative: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().expect("a file path has a parent"))
            .expect("create the parent folder");
        fs::write(&path, contents).expect("write the test file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
