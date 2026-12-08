//! Host operating system classification for behavior that upstream switches on
//! `process.platform === 'win32'`, plus host path helpers.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The host platform family the CLI is running on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostPlatform {
    /// Linux, macOS, and other Unix-like hosts.
    // Only constructed by tests and the non-Windows `current()` on Windows builds.
    #[cfg_attr(windows, allow(dead_code))]
    Posix,
    /// Windows hosts.
    Windows,
}

impl HostPlatform {
    /// Returns the platform family of the running host.
    pub(crate) fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(not(windows))]
        {
            Self::Posix
        }
    }

    /// Returns true for Windows hosts.
    pub(crate) fn is_windows(self) -> bool {
        self == Self::Windows
    }
}

/// Canonicalizes a host path like `fs::canonicalize`, but returns the
/// conventional `C:\...` or `\\server\share` form on Windows instead of the
/// verbatim `\\?\` form. Upstream works with `path.resolve` output, and
/// verbatim paths would leak into `${localWorkspaceFolder}`, container labels
/// and bind mount sources.
pub(crate) fn canonicalize_path(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    fs::canonicalize(path).map(|canonical| strip_windows_verbatim_prefix(&canonical))
}

/// Removes a Windows verbatim prefix from drive (`\\?\C:\`) and UNC
/// (`\\?\UNC\`) paths. Other paths, including verbatim device and volume
/// paths that have no conventional spelling, are returned unchanged.
pub(crate) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path.to_path_buf();
    };
    if let Some(unc) = rest.strip_prefix(r"UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    let bytes = rest.as_bytes();
    let is_drive_path = bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\');
    if is_drive_path {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{canonicalize_path, strip_windows_verbatim_prefix, HostPlatform};

    #[test]
    fn strip_windows_verbatim_prefix_handles_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Users\demo\project")),
            PathBuf::from(r"C:\Users\demo\project")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\project")),
            PathBuf::from(r"\\server\share\project")
        );
    }

    #[test]
    fn strip_windows_verbatim_prefix_preserves_other_paths() {
        for path in [
            r"C:\Users\demo",
            r"\\server\share",
            "/home/demo/project",
            r"\\?\GLOBALROOT\Device\Harddisk0",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\dir",
            r"\\?\",
        ] {
            assert_eq!(
                strip_windows_verbatim_prefix(Path::new(path)),
                PathBuf::from(path)
            );
        }
    }

    #[test]
    fn canonicalize_path_resolves_existing_paths_without_verbatim_prefix() {
        let root = crate::test_support::unique_temp_dir("host-platform-canonicalize");
        std::fs::create_dir_all(root.join("nested")).expect("nested dir");

        let canonical = canonicalize_path(root.join("nested").join("..")).expect("canonical");

        assert_eq!(canonical, canonicalize_path(&root).expect("canonical root"));
        assert!(!canonical.to_string_lossy().starts_with(r"\\?\"));
        assert!(canonical.is_absolute());
        assert!(canonicalize_path(root.join("missing")).is_err());

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn current_matches_compile_target() {
        assert_eq!(HostPlatform::current().is_windows(), cfg!(windows));
        assert!(HostPlatform::Windows.is_windows());
        assert!(!HostPlatform::Posix.is_windows());
    }
}
