use anyhow::{Context, Result, bail};
use console::style;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::ServerConfig;
use crate::ssh::AskpassHelper;
use crate::transfer::direction::TransferDirection;
use crate::transfer::router::TransferMethod;
use crate::utils::{shell_escape_remote, shell_escape_local, scp_escape_remote};

/// Ensure a directory path ends with '/'.
fn ensure_trailing_slash(path: &str) -> String {
    if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{}/", path)
    }
}

fn apply_askpass_env(cmd: &mut Command, askpass: &AskpassHelper) {
    askpass.apply_env(cmd);
}

/// Count the number of files under a set of local paths (recursive).
fn count_local_files(paths: &[String]) -> u64 {
    let mut count = 0u64;
    for p in paths {
        count_files_recursive(Path::new(p), &mut count);
    }
    count
}

fn count_files_recursive(path: &Path, count: &mut u64) {
    if path.is_file() {
        *count += 1;
        return;
    }
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            count_files_recursive(&e.path(), count);
        }
    }
}

const SCP_MANY_FILES_THRESHOLD: u64 = 50;

/// Print a warning when scp -r is used with many small files.
fn warn_scp_many_files(file_count: u64) {
    if file_count >= SCP_MANY_FILES_THRESHOLD {
        eprintln!(
            "  {}",
            style(format!(
                "Note: Transferring {} files via scp -r (no rsync available).",
                file_count
            )).yellow()
        );
        eprintln!(
            "  {}",
            style("This may be slow. Consider compressing the folder first, or installing rsync.")
                .yellow()
        );
        eprintln!();
    }
}

/// Build the display command string (for user preview, no password exposed).
pub fn build_command_display(
    direction: &TransferDirection,
    method: &TransferMethod,
    server: &ServerConfig,
) -> String {
    let target = format!("{}@{}", server.username, server.host);
    let port = server.port;

    match (direction, method) {
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Scp) => {
            format!("scp -P {} {} {}:{}", port, &local_paths[0], target, remote_dest)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Scp) => {
            format!("scp -P {} {}:{} {}", port, target, &remote_paths[0], local_dest)
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::ScpRecursive) => {
            let srcs = local_paths.join(" ");
            format!("scp -r -P {} {} {}:{}", port, srcs, target, remote_dest)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::ScpRecursive) => {
            let srcs: Vec<String> = remote_paths.iter().map(|p| format!("{}:{}", target, p)).collect();
            format!("scp -r -P {} {} {}", port, srcs.join(" "), local_dest)
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Rsync) => {
            let srcs = local_paths.join(" ");
            let dest = ensure_trailing_slash(remote_dest);
            format!("rsync -avz --progress -e \"ssh -p {}\" {} {}:{}", port, srcs, target, dest)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Rsync) => {
            let srcs: Vec<String> = remote_paths.iter().map(|p| format!("{}:{}", target, p)).collect();
            let dest = ensure_trailing_slash(local_dest);
            format!("rsync -avz --progress -e \"ssh -p {}\" {} {}", port, srcs.join(" "), dest)
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::TarSsh) => {
            let src = &local_paths[0];
            let parent = Path::new(src).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
            let name = Path::new(src).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
            format!("tar cf - -C {} {} | ssh -p {} {} \"tar xf - -C {}\"", parent, name, port, target, remote_dest)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::TarSsh) => {
            let src = &remote_paths[0];
            let parent = Path::new(src).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
            let name = Path::new(src).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
            format!("ssh -p {} {} \"tar cf - -C {} {}\" | tar xf - -C {}", port, target, parent, name, local_dest)
        }
    }
}

/// Execute the transfer command.
pub fn execute_transfer(
    direction: &TransferDirection,
    method: &TransferMethod,
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<()> {
    let target = format!("{}@{}", server.username, server.host);
    let port = server.port.to_string();

    match (direction, method) {
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Scp) => {
            let mut cmd = Command::new("scp");
            apply_askpass_env(&mut cmd, askpass);
            askpass.apply_control_args(&mut cmd);
            cmd.arg("-P").arg(&port);
            cmd.arg(&local_paths[0]);
            cmd.arg(format!("{}:{}", target, scp_escape_remote(remote_dest)));
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Scp) => {
            let mut cmd = Command::new("scp");
            apply_askpass_env(&mut cmd, askpass);
            askpass.apply_control_args(&mut cmd);
            cmd.arg("-P").arg(&port);
            cmd.arg(format!("{}:{}", target, scp_escape_remote(&remote_paths[0])));
            cmd.arg(local_dest);
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::ScpRecursive) => {
            warn_scp_many_files(count_local_files(local_paths));
            let mut cmd = Command::new("scp");
            apply_askpass_env(&mut cmd, askpass);
            askpass.apply_control_args(&mut cmd);
            cmd.arg("-r").arg("-P").arg(&port);
            for p in local_paths {
                cmd.arg(p);
            }
            cmd.arg(format!("{}:{}", target, scp_escape_remote(remote_dest)));
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::ScpRecursive) => {
            let mut cmd = Command::new("scp");
            apply_askpass_env(&mut cmd, askpass);
            askpass.apply_control_args(&mut cmd);
            cmd.arg("-r").arg("-P").arg(&port);
            for p in remote_paths {
                cmd.arg(format!("{}:{}", target, scp_escape_remote(p)));
            }
            cmd.arg(local_dest);
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Rsync) => {
            let mut cmd = Command::new("rsync");
            apply_askpass_env(&mut cmd, askpass);
            cmd.arg("-avz").arg("--progress");
            let ssh_cmd = format!("ssh -p {}{}", server.port, askpass.control_opts_str());
            cmd.arg("-e").arg(&ssh_cmd);
            for p in local_paths {
                cmd.arg(p);
            }
            let dest = ensure_trailing_slash(remote_dest);
            cmd.arg(format!("{}:{}", target, shell_escape_remote(&dest)));
            run_inherited(cmd, "rsync")
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Rsync) => {
            let mut cmd = Command::new("rsync");
            apply_askpass_env(&mut cmd, askpass);
            cmd.arg("-avz").arg("--progress");
            let ssh_cmd = format!("ssh -p {}{}", server.port, askpass.control_opts_str());
            cmd.arg("-e").arg(&ssh_cmd);
            for p in remote_paths {
                cmd.arg(format!("{}:{}", target, shell_escape_remote(p)));
            }
            let dest = ensure_trailing_slash(local_dest);
            cmd.arg(&dest);
            run_inherited(cmd, "rsync")
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::TarSsh) => {
            let src = &local_paths[0];
            let parent = Path::new(src).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
            let name = Path::new(src).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
            let ctl = askpass.control_opts_str();
            let pipeline = format!(
                "tar cf - -C {} {} | ssh{} -p {} {} \"tar xf - -C {}\"",
                shell_escape_local(&parent), shell_escape_local(&name),
                ctl, server.port, target, shell_escape_remote(remote_dest),
            );
            run_piped_command(&pipeline, askpass)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::TarSsh) => {
            let src = &remote_paths[0];
            let parent = Path::new(src).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
            let name = Path::new(src).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
            let ctl = askpass.control_opts_str();
            let pipeline = format!(
                "ssh{} -p {} {} \"tar cf - -C {} {}\" | tar xf - -C {}",
                ctl, server.port, target,
                shell_escape_remote(&parent), shell_escape_remote(&name),
                shell_escape_local(local_dest),
            );
            run_piped_command(&pipeline, askpass)
        }
    }
}

fn run_inherited(mut cmd: Command, name: &str) -> Result<()> {
    cmd.stdin(Stdio::inherit());
    cmd.stdout(Stdio::inherit());
    cmd.stderr(Stdio::inherit());

    let status = cmd.status().with_context(|| format!("Failed to execute {}", name))?;
    if !status.success() {
        bail!("{} exited with status: {}", name, status);
    }
    Ok(())
}

fn run_piped_command(pipeline: &str, askpass: &AskpassHelper) -> Result<()> {
    #[cfg(unix)]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.arg("-c").arg(pipeline);
        c
    };

    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("powershell");
        c.arg("-Command").arg(pipeline);
        c
    };

    apply_askpass_env(&mut cmd, askpass);
    cmd.stdin(Stdio::inherit());
    cmd.stdout(Stdio::inherit());
    cmd.stderr(Stdio::inherit());

    let status = cmd.status().context("Failed to execute piped transfer command")?;
    if !status.success() {
        bail!("Transfer command exited with status: {}", status);
    }
    Ok(())
}
