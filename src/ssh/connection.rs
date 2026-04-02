use anyhow::{Context, Result, bail};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::config::ServerConfig;

#[derive(Debug)]
#[allow(dead_code)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// Manages the temporary askpass helper script.
pub struct AskpassHelper {
    pub path: PathBuf,
    #[allow(dead_code)]
    pub askpass_supported: bool,
}

impl AskpassHelper {
    /// Create the askpass helper script with the given password.
    pub fn new(password: &str) -> Result<Self> {
        let temp_dir = std::env::temp_dir();
        let id = uuid::Uuid::new_v4();

        #[cfg(unix)]
        let path = temp_dir.join(format!("husync_askpass_{}.sh", id));
        #[cfg(windows)]
        let path = temp_dir.join(format!("husync_askpass_{}.ps1", id));

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let escaped_pw = password.replace('\'', "'\\''");
            let content = format!("#!/bin/sh\necho '{}'\n", escaped_pw);
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .open(&path)
                .with_context(|| format!("Failed to create askpass script at {}", path.display()))?;
            fs::write(&path, content)
                .with_context(|| "Failed to write askpass script")?;
        }

        #[cfg(windows)]
        {
            let escaped_pw = password.replace('\'', "''");
            let content = format!("Write-Host '{}'\n", escaped_pw);
            fs::write(&path, content)
                .with_context(|| "Failed to write askpass script")?;
        }

        Ok(Self {
            path,
            askpass_supported: true,
        })
    }

    /// Get the SSH_ASKPASS value appropriate for the platform.
    pub fn askpass_value(&self) -> String {
        #[cfg(windows)]
        {
            format!(
                "powershell -ExecutionPolicy Bypass -File {}",
                self.path.display()
            )
        }
        #[cfg(not(windows))]
        {
            self.path.display().to_string()
        }
    }

    /// Apply askpass environment variables to a Command.
    pub fn apply_env(&self, cmd: &mut Command) {
        cmd.env("SSH_ASKPASS", self.askpass_value());
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env("DISPLAY", ":0");
    }

    /// Clean up the askpass script file.
    pub fn cleanup(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Drop for AskpassHelper {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// Handles SSH command execution for a specific server.
pub struct SshRunner<'a> {
    server: &'a ServerConfig,
    askpass: &'a AskpassHelper,
}

impl<'a> SshRunner<'a> {
    pub fn new(server: &'a ServerConfig, askpass: &'a AskpassHelper) -> Self {
        Self { server, askpass }
    }

    /// Execute an SSH command.
    ///
    /// - `remote_cmd`: the command to run on the remote server
    /// - `interactive_tty`: if true, allocates a TTY (-t) and inherits stdio
    /// - `capture_output`: if true, captures stdout/stderr instead of inheriting
    pub fn run(
        &self,
        remote_cmd: &str,
        interactive_tty: bool,
        capture_output: bool,
    ) -> Result<CommandOutput> {
        let mut cmd = Command::new("ssh");

        // Apply askpass env vars
        self.askpass.apply_env(&mut cmd);

        // Port
        cmd.arg("-p").arg(self.server.port.to_string());

        // TTY allocation
        if interactive_tty {
            cmd.arg("-t");
        }

        // User@host
        cmd.arg(format!("{}@{}", self.server.username, self.server.host));

        // Remote command
        cmd.arg(remote_cmd);

        if capture_output {
            cmd.stdin(Stdio::null());
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::piped());

            let output = cmd.output().context("Failed to execute SSH command")?;

            Ok(CommandOutput {
                stdout: String::from_utf8_lossy(&output.stdout).to_string(),
                stderr: String::from_utf8_lossy(&output.stderr).to_string(),
                success: output.status.success(),
            })
        } else {
            cmd.stdin(Stdio::inherit());
            cmd.stdout(Stdio::inherit());
            cmd.stderr(Stdio::inherit());

            let status = cmd.status().context("Failed to execute SSH command")?;

            Ok(CommandOutput {
                stdout: String::new(),
                stderr: String::new(),
                success: status.success(),
            })
        }
    }

}

/// Perform the initial SSH connection test (Step 3c).
/// Phase 1: Host key checking (interactive, no askpass)
/// Phase 2: Authenticated connection with askpass
pub fn test_connection(server: &ServerConfig, askpass: &AskpassHelper) -> Result<()> {
    let target = format!("{}@{}", server.username, server.host);

    // Phase 1: Host key checking (interactive)
    // We disable password auth so it only checks the host key (and potentially SSH keys).
    // If the host is unknown, SSH will prompt the user (via inherited stdin).
    println!("Checking host key...");
    let mut phase1 = Command::new("ssh");
    phase1
        .arg("-o").arg("PasswordAuthentication=no")
        .arg("-o").arg("KbdInteractiveAuthentication=no")
        .arg("-o").arg("StrictHostKeyChecking=ask")
        .arg("-p").arg(server.port.to_string())
        .arg(&target)
        .arg("echo husync-hostcheck");
    phase1.stdin(Stdio::inherit());
    phase1.stdout(Stdio::inherit());
    phase1.stderr(Stdio::inherit());

    let status1 = phase1.status().context("Failed to execute SSH for host key check")?;

    // If phase 1 succeeded with key auth, we could skip phase 2,
    // but we still test askpass to be sure.
    if status1.success() {
        println!("Host key verified (key-based auth available).");
    }
    // "Permission denied" is expected here — means host key is fine.

    // Phase 2: Authenticated connection with askpass
    println!("Authenticating...");
    let mut phase2 = Command::new("ssh");
    askpass.apply_env(&mut phase2);
    phase2
        .arg("-o").arg("StrictHostKeyChecking=ask")
        .arg("-p").arg(server.port.to_string())
        .arg(&target)
        .arg("echo husync-connected");
    phase2.stdin(Stdio::null());
    phase2.stdout(Stdio::piped());
    phase2.stderr(Stdio::piped());

    let output2 = phase2.output().context("Failed to execute SSH authentication")?;
    let stdout = String::from_utf8_lossy(&output2.stdout);

    if stdout.contains("husync-connected") {
        println!(
            "{}",
            console::style("Connected successfully!").green()
        );
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output2.stderr);
        bail!(
            "SSH connection failed.\n\
             Please check:\n  \
             - Hostname/IP: {}\n  \
             - Port: {}\n  \
             - Username: {}\n  \
             - Password\n\n\
             SSH error: {}",
            server.host,
            server.port,
            server.username,
            stderr.trim()
        );
    }
}
