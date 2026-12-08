//! Host operating system classification for behavior that upstream switches on
//! `process.platform === 'win32'`, plus host path helpers.

use std::ffi::OsString;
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
    let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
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

/// Resolves the program a host command should spawn. On Windows this mirrors
/// upstream `findLocalWindowsExecutable`: absolute and relative paths, then
/// `PATH` entries plus the Docker Desktop resources folder, are probed with each
/// `PATHEXT` extension so `.cmd` and `.bat` shims resolve like they do for the
/// Node CLI. Unresolved names are returned unchanged and fail at spawn time.
/// Other hosts always return the program unchanged.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resolve_host_program(
    program: &str,
    cwd: Option<&Path>,
    platform: HostPlatform,
    env: impl Fn(&str) -> Option<OsString>,
) -> String {
    if !platform.is_windows() || program.is_empty() {
        return program.to_string();
    }
    let extensions = env("PATHEXT")
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string())
        .split(';')
        .filter(|extension| !extension.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>();
    let with_extension = |candidate: PathBuf| {
        find_with_executable_extension(&candidate, &extensions)
            .map(|path| path.to_string_lossy().into_owned())
    };

    let base_dir = || {
        cwd.map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
    };
    let program_path = Path::new(program);
    if program_path.is_absolute() {
        return with_extension(program_path.to_path_buf()).unwrap_or_else(|| program.to_string());
    }
    if program.contains(['/', '\\']) {
        // Rebuild from components so mixed separators normalize like `path.join`.
        let full_path = base_dir()
            .join(program_path)
            .components()
            .collect::<PathBuf>();
        return with_extension(full_path.clone())
            .unwrap_or_else(|| full_path.to_string_lossy().into_owned());
    }

    let Some(path_value) = env("PATH") else {
        return program.to_string();
    };
    let docker_desktop_bin =
        PathBuf::from(env("ProgramW6432").unwrap_or_else(|| OsString::from(r"C:\Program Files")))
            .join("Docker")
            .join("Docker")
            .join("resources")
            .join("bin");
    std::env::split_paths(&path_value)
        .filter(|entry| !entry.as_os_str().is_empty())
        .chain(std::iter::once(docker_desktop_bin))
        .find_map(|entry| {
            let base = if entry.is_absolute() {
                entry
            } else {
                base_dir().join(entry)
            };
            with_extension(base.join(program))
        })
        .unwrap_or_else(|| program.to_string())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn find_with_executable_extension(path: &Path, extensions: &[String]) -> Option<PathBuf> {
    let has_executable_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions.contains(&format!(".{}", extension.to_ascii_lowercase()))
        });
    if has_executable_extension {
        return path.is_file().then(|| path.to_path_buf());
    }
    extensions.iter().find_map(|extension| {
        let mut candidate = path.as_os_str().to_os_string();
        candidate.push(extension);
        let candidate = PathBuf::from(candidate);
        candidate.is_file().then_some(candidate)
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        canonicalize_path, resolve_host_program, strip_windows_verbatim_prefix, HostPlatform,
    };

    struct ProgramFixture {
        root: PathBuf,
        bin: PathBuf,
    }

    impl ProgramFixture {
        fn new() -> Self {
            let root = crate::test_support::unique_temp_dir("host-platform-program");
            let bin = root.join("bin");
            std::fs::create_dir_all(&bin).expect("bin dir");
            Self { root, bin }
        }

        fn touch(&self, relative: &str) -> PathBuf {
            let path = relative
                .split('/')
                .fold(self.root.clone(), |path, segment| path.join(segment));
            std::fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
            std::fs::write(&path, "").expect("program file");
            path
        }

        fn env(
            &self,
            extra: &[(&str, &std::ffi::OsStr)],
        ) -> impl Fn(&str) -> Option<std::ffi::OsString> {
            let mut values = std::collections::HashMap::new();
            values.insert(
                "PATH".to_string(),
                std::env::join_paths([self.root.join("empty"), self.bin.clone()])
                    .expect("path value"),
            );
            values.insert("PATHEXT".to_string(), ".COM;.EXE;.BAT;.CMD".into());
            for (key, value) in extra {
                values.insert((*key).to_string(), (*value).to_os_string());
            }
            move |name: &str| values.get(name).cloned()
        }
    }

    impl Drop for ProgramFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn resolve_host_program_keeps_programs_unchanged_on_posix_hosts() {
        let fixture = ProgramFixture::new();
        fixture.touch("bin/docker-compose.cmd");

        assert_eq!(
            resolve_host_program(
                "docker-compose",
                None,
                HostPlatform::Posix,
                fixture.env(&[])
            ),
            "docker-compose"
        );
    }

    #[test]
    fn resolve_host_program_resolves_relative_path_entries_against_cwd_on_windows_hosts() {
        let fixture = ProgramFixture::new();
        let shim = fixture.touch("relative-bin/engine.cmd");
        let path = std::ffi::OsString::from("relative-bin");

        assert_eq!(
            resolve_host_program(
                "engine",
                Some(&fixture.root),
                HostPlatform::Windows,
                |name| (name == "PATH").then(|| path.clone())
            ),
            shim.to_string_lossy()
        );
    }

    #[test]
    fn resolve_host_program_searches_path_with_pathext_on_windows_hosts() {
        let fixture = ProgramFixture::new();
        let shim = fixture.touch("bin/docker-compose.cmd");

        assert_eq!(
            resolve_host_program(
                "docker-compose",
                None,
                HostPlatform::Windows,
                fixture.env(&[])
            ),
            shim.to_string_lossy()
        );
    }

    #[test]
    fn resolve_host_program_prefers_pathext_order_and_matches_extensions_case_insensitively() {
        let fixture = ProgramFixture::new();
        let exe = fixture.touch("bin/podman.exe");
        fixture.touch("bin/podman.cmd");
        let explicit = fixture.touch("bin/tool.CMD");
        let helper = fixture.touch("bin/helper.bat");

        let env = fixture.env(&[]);
        assert_eq!(
            resolve_host_program("podman", None, HostPlatform::Windows, &env),
            exe.to_string_lossy()
        );
        assert_eq!(
            resolve_host_program("helper.bat", None, HostPlatform::Windows, &env),
            helper.to_string_lossy(),
            "names that already carry an executable extension are probed as-is"
        );
        assert_eq!(
            resolve_host_program(
                &explicit.to_string_lossy(),
                None,
                HostPlatform::Windows,
                &env
            ),
            explicit.to_string_lossy()
        );
    }

    #[test]
    fn resolve_host_program_resolves_absolute_and_relative_paths_on_windows_hosts() {
        let fixture = ProgramFixture::new();
        let absolute = fixture.touch("tools/engine.bat");
        let relative = fixture.touch("work/scripts/init.cmd");
        let env = fixture.env(&[]);

        assert_eq!(
            resolve_host_program(
                &fixture.root.join("tools").join("engine").to_string_lossy(),
                None,
                HostPlatform::Windows,
                &env
            ),
            absolute.to_string_lossy()
        );
        assert_eq!(
            resolve_host_program(
                "scripts/init",
                Some(&fixture.root.join("work")),
                HostPlatform::Windows,
                &env
            ),
            relative.to_string_lossy()
        );
        assert_eq!(
            resolve_host_program(
                "scripts/missing",
                Some(&fixture.root.join("work")),
                HostPlatform::Windows,
                &env
            ),
            fixture
                .root
                .join("work")
                .join("scripts")
                .join("missing")
                .to_string_lossy()
        );
        assert_eq!(
            resolve_host_program("missing/tool", None, HostPlatform::Windows, &env),
            std::env::current_dir()
                .expect("current dir")
                .join("missing")
                .join("tool")
                .to_string_lossy()
        );
        let missing = fixture.root.join("tools").join("missing");
        assert_eq!(
            resolve_host_program(
                &missing.to_string_lossy(),
                None,
                HostPlatform::Windows,
                &env
            ),
            missing.to_string_lossy()
        );
    }

    #[test]
    fn resolve_host_program_falls_back_to_docker_desktop_resources_on_windows_hosts() {
        let fixture = ProgramFixture::new();
        let program_files = fixture.root.join("Program Files");
        let docker = fixture.touch("Program Files/Docker/Docker/resources/bin/docker.exe");
        let env = fixture.env(&[("ProgramW6432", program_files.as_os_str())]);

        assert_eq!(
            resolve_host_program("docker", None, HostPlatform::Windows, &env),
            docker.to_string_lossy()
        );
    }

    #[test]
    fn resolve_host_program_leaves_unresolved_names_and_defaults_pathext_on_windows_hosts() {
        let fixture = ProgramFixture::new();
        let shim = fixture.touch("bin/compose.bat");
        let path = std::env::join_paths([fixture.bin.clone()]).expect("path");
        let without_pathext = |name: &str| (name == "PATH").then(|| path.clone());

        assert_eq!(
            resolve_host_program("compose", None, HostPlatform::Windows, without_pathext),
            shim.to_string_lossy()
        );
        assert_eq!(
            resolve_host_program("missing", None, HostPlatform::Windows, without_pathext),
            "missing"
        );
        assert_eq!(
            resolve_host_program("missing", None, HostPlatform::Windows, |_| None),
            "missing"
        );
    }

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
