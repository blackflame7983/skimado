//! テストだけが使う、一時フォルダー。

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
};

/// 破棄すると、中身ごと消える。
pub struct TestDir(PathBuf);

impl TestDir {
    /// `name` は、同時に動くほかのテストと重ならない名前。
    pub fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("skimado-{}-{name}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
