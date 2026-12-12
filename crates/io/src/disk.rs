//! Free space and filesystem identity of a directory.

use rustix::fs::statvfs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Bytes an unprivileged process can still write on the filesystem holding `path`.
pub fn free_bytes(path: &Path) -> io::Result<u64> {
    let stat = statvfs(path)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// The device holding `path`, which tells whether two directories share a filesystem.
pub fn device(path: &Path) -> io::Result<u64> {
    Ok(path.metadata()?.dev())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn a_directory_has_free_space() {
        let root = tempdir().unwrap();

        assert!(free_bytes(root.path()).unwrap() > 0);
    }

    #[test]
    fn a_directory_and_its_child_share_a_device() {
        let root = tempdir().unwrap();
        let child = root.path().join("child");
        std::fs::create_dir(&child).unwrap();

        assert_eq!(device(root.path()).unwrap(), device(&child).unwrap());
    }

    #[test]
    fn a_missing_path_is_an_error() {
        let root = tempdir().unwrap();
        let missing = root.path().join("missing");

        assert!(free_bytes(&missing).is_err());
        assert!(device(&missing).is_err());
    }
}
