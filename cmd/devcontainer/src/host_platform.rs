//! Host operating system classification for behavior that upstream switches on
//! `process.platform === 'win32'`.

/// The host platform family the CLI is running on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostPlatform {
    /// Linux, macOS, and other Unix-like hosts.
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

#[cfg(test)]
mod tests {
    use super::HostPlatform;

    #[test]
    fn current_matches_compile_target() {
        assert_eq!(HostPlatform::current().is_windows(), cfg!(windows));
        assert!(HostPlatform::Windows.is_windows());
        assert!(!HostPlatform::Posix.is_windows());
    }
}
