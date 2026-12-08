//! Lifecycle process request construction for container and host commands.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use crate::commands::common;
use crate::host_platform::HostPlatform;
use crate::process_runner::ProcessRequest;

use super::super::context::configured_user;
use super::LifecycleCommand;

pub(super) fn lifecycle_exec_args(
    configuration: &Value,
    remote_env: &HashMap<String, String>,
    remote_workspace_folder: &str,
    container_id: &str,
    command: LifecycleCommand,
) -> Vec<String> {
    let mut engine_args = vec![
        "exec".to_string(),
        "--workdir".to_string(),
        remote_workspace_folder.to_string(),
    ];
    if let Some(user) = configured_user(configuration) {
        engine_args.push("--user".to_string());
        engine_args.push(user.to_string());
    }
    for (key, value) in remote_env {
        engine_args.push("-e".to_string());
        engine_args.push(format!("{key}={value}"));
    }
    engine_args.push(container_id.to_string());
    match command {
        LifecycleCommand::Shell(command) => {
            engine_args.push("/bin/sh".to_string());
            engine_args.push("-lc".to_string());
            engine_args.push(command);
        }
        LifecycleCommand::Exec(parts) => engine_args.extend(parts),
    }
    engine_args
}

pub(super) fn host_lifecycle_request(
    args: &[String],
    workspace_folder: &Path,
    command: LifecycleCommand,
) -> ProcessRequest {
    host_lifecycle_request_for_platform(
        args,
        workspace_folder,
        command,
        HostPlatform::current(),
        std::env::var("ComSpec").ok(),
    )
}

/// Builds a host-side lifecycle process request. Mirrors upstream
/// `runInitializeCommand`: string commands run through `/bin/sh -c` on POSIX
/// hosts and through `%ComSpec% /c` (falling back to `cmd.exe`) on Windows,
/// where array commands also have `/` in the program path turned into `\`.
pub(super) fn host_lifecycle_request_for_platform(
    args: &[String],
    workspace_folder: &Path,
    command: LifecycleCommand,
    platform: HostPlatform,
    comspec: Option<String>,
) -> ProcessRequest {
    let (program, request_args) = match command {
        LifecycleCommand::Shell(command) if platform.is_windows() => (
            comspec
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "cmd.exe".to_string()),
            vec!["/c".to_string(), command],
        ),
        LifecycleCommand::Shell(command) => {
            ("/bin/sh".to_string(), vec!["-c".to_string(), command])
        }
        LifecycleCommand::Exec(parts) => {
            let mut parts = parts.into_iter();
            let program = parts.next().unwrap_or_default();
            let program = if platform.is_windows() {
                program.replace('/', "\\")
            } else {
                program
            };
            (program, parts.collect())
        }
    };
    common::runtime_process_request(
        args,
        program,
        request_args,
        Some(workspace_folder.to_path_buf()),
    )
}
