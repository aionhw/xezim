use std::fs::{self, DirBuilder};
use std::io;
use std::path::{Path, PathBuf};

/// An exclusive directory that owns temporary compiler inputs and outputs.
pub(super) struct TempBuildDir(PathBuf);

impl TempBuildDir {
    pub(super) fn new(parent: &Path, prefix: &str) -> io::Result<Self> {
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..10 {
            let path = parent.join(format!("{prefix}-{:032x}", rand::random::<u128>()));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a unique temporary build directory",
        ))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempBuildDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn builds_use_distinct_private_directories_and_clean_up() {
        let parent = std::env::temp_dir();
        let first = TempBuildDir::new(&parent, "xezim-build-test").unwrap();
        let second = TempBuildDir::new(&parent, "xezim-build-test").unwrap();
        assert_ne!(first.path(), second.path());
        let mode = fs::metadata(first.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        let path = first.path().to_owned();
        fs::write(path.join("object"), b"test").unwrap();
        drop(first);
        assert!(!path.exists());
        assert!(second.path().exists());
    }
}
