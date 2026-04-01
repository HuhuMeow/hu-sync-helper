use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::ServerConfig;
use crate::ssh::AskpassHelper;
use crate::transfer::direction::TransferDirection;
use crate::transfer::router::TransferMethod;
use crate::utils::{shell_escape_remote, shell_escape_local};

/// Apply askpass env vars to a non-SSH command (scp, rsync) that needs SSH auth.
fn apply_askpass_env(cmd: &mut Command, askpass: &AskpassHelper) {
    askpass.apply_env(cmd);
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
            format!(
                "scp -P {} {} {}:{}",
                port,
                &local_paths[0],
                target,
                remote_dest,
            )
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Scp) => {
            format!(
                "scp -P {} {}:{} {}",
                port,
                target,
                &remote_paths[0],
                local_dest,
            )
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Rsync) => {
            let srcs = local_paths.join(" ");
            format!(
                "rsync -avz --progress -e \"ssh -p {}\" {} {}:{}",
                port, srcs, target, remote_dest,
            )
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Rsync) => {
            let srcs: Vec<String> = remote_paths
                .iter()
                .map(|p| format!("{}:{}", target, p))
                .collect();
            format!(
                "rsync -avz --progress -e \"ssh -p {}\" {} {}",
                port,
                srcs.join(" "),
                local_dest,
            )
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::TarSsh) => {
            let src = &local_paths[0];
            let parent = Path::new(src)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| src.clone());
            format!(
                "tar cf - -C {} {} | ssh -p {} {} \"tar xf - -C {}\"",
                parent, name, port, target, remote_dest,
            )
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::TarSsh) => {
            let src = &remote_paths[0];
            let parent = Path::new(src)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| src.clone());
            format!(
                "ssh -p {} {} \"tar cf - -C {} {}\" | tar xf - -C {}",
                port, target, parent, name, local_dest,
            )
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
            cmd.arg("-P").arg(&port);
            cmd.arg(&local_paths[0]);
            cmd.arg(format!("{}:{}", target, shell_escape_remote(remote_dest)));
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Scp) => {
            let mut cmd = Command::new("scp");
            apply_askpass_env(&mut cmd, askpass);
            cmd.arg("-P").arg(&port);
            cmd.arg(format!("{}:{}", target, shell_escape_remote(&remote_paths[0])));
            cmd.arg(local_dest);
            run_inherited(cmd, "scp")
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::Rsync) => {
            let mut cmd = Command::new("rsync");
            apply_askpass_env(&mut cmd, askpass);
            cmd.arg("-avz").arg("--progress");
            cmd.arg("-e").arg(format!("ssh -p {}", server.port));
            for p in local_paths {
                cmd.arg(p);
            }
            cmd.arg(format!("{}:{}", target, shell_escape_remote(remote_dest)));
            run_inherited(cmd, "rsync")
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::Rsync) => {
            let mut cmd = Command::new("rsync");
            apply_askpass_env(&mut cmd, askpass);
            cmd.arg("-avz").arg("--progress");
            cmd.arg("-e").arg(format!("ssh -p {}", server.port));
            for p in remote_paths {
                cmd.arg(format!("{}:{}", target, shell_escape_remote(p)));
            }
            cmd.arg(local_dest);
            run_inherited(cmd, "rsync")
        }
        (TransferDirection::Upload { local_paths, remote_dest }, TransferMethod::TarSsh) => {
            let src = &local_paths[0];
            let parent = Path::new(src)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| src.clone());

            let pipeline = format!(
                "tar cf - -C {} {} | ssh -p {} {} \"tar xf - -C {}\"",
                shell_escape_local(&parent),
                shell_escape_local(&name),
                server.port,
                target,
                shell_escape_remote(remote_dest),
            );

            run_piped_command(&pipeline, askpass)
        }
        (TransferDirection::Download { remote_paths, local_dest }, TransferMethod::TarSsh) => {
            let src = &remote_paths[0];
            let parent = Path::new(src)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| src.clone());

            let pipeline = format!(
                "ssh -p {} {} \"tar cf - -C {} {}\" | tar xf - -C {}",
                server.port,
                target,
                shell_escape_remote(&parent),
                shell_escape_remote(&name),
                shell_escape_local(local_dest),
            );

            run_piped_command(&pipeline, askpass)
        }
    }
}

/// Run a command with inherited stdio and check the exit status.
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

/// Run a piped command through the appropriate shell.
/// On Unix: sh -c
/// On Windows: powershell -Command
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
