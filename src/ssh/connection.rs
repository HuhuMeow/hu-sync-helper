use anyhow::{Context, Result, bail};
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::ServerConfig;

#[derive(Debug)]
#[allow(dead_code)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// Result of a TCP connectivity check.
#[derive(Debug, Clone)]
pub enum ConnectivityResult {
    Ok(u64),
    Failed,
}

/// Manages the temporary askpass helper script and SSH connection multiplexing.
pub struct AskpassHelper {
    pub path: PathBuf,
    #[allow(dead_code)]
    pub askpass_supported: bool,
    /// Unix ControlMaster socket path (None on Windows or before enable_multiplexing)
    control_path: Option<PathBuf>,
    /// Server target string for cleanup ("user@host")
    control_target: Option<String>,
    /// Server port for cleanup
    control_port: Option<u16>,
}

impl AskpassHelper {
    pub fn new(password: &str) -> Result<Self> {
        let temp_dir = std::env::temp_dir();
        let id = uuid::Uuid::new_v4();

        #[cfg(unix)]
        let path = temp_dir.join(format!("husync_askpass_{}.sh", id));
        #[cfg(windows)]
        let path = temp_dir.join(format!("husync_askpass_{}.bat", id));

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
            // Batch escaping: ^ is the escape character for special chars in cmd.exe
            let escaped_pw = password
                .replace('^', "^^")
                .replace('&', "^&")
                .replace('|', "^|")
                .replace('<', "^<")
                .replace('>', "^>")
                .replace('%', "%%");
            let content = format!("@echo off\r\necho {}\r\n", escaped_pw);
            fs::write(&path, content)
                .with_context(|| "Failed to write askpass script")?;
        }

        Ok(Self {
            path,
            askpass_supported: true,
            control_path: None,
            control_target: None,
            control_port: None,
        })
    }

    /// Enable SSH connection multiplexing (Unix only).
    /// Call this after a successful connection test.
    /// All subsequent SSH commands via SshRunner will reuse a single connection.
    pub fn enable_multiplexing(&mut self, server: &ServerConfig) {
        #[cfg(unix)]
        {
            let cp = std::env::temp_dir()
                .join(format!("husync_ctl_{}", std::process::id()));
            self.control_path = Some(cp);
            self.control_target = Some(format!("{}@{}", server.username, server.host));
            self.control_port = Some(server.port);
        }
        #[cfg(windows)]
        {
            let _ = server; // ControlMaster not supported on Windows
        }
    }

    /// Get the control socket path (for ctrlc handler cleanup).
    pub fn control_path(&self) -> Option<&PathBuf> {
        self.control_path.as_ref()
    }

    pub fn askpass_value(&self) -> String {
        #[cfg(windows)]
        {
            format!("\"{}\"", self.path.display())
        }
        #[cfg(not(windows))]
        {
            self.path.display().to_string()
        }
    }

    /// Apply askpass environment variables to a Command.
    /// Use `interactive = false` for normal commands.
    /// Use `interactive = true` for TTY sessions (e.g., yazi) — this avoids
    /// setting SSH_ASKPASS_REQUIRE=force, which would prevent SSH from
    /// properly allocating a terminal for the interactive program.
    pub fn apply_env(&self, cmd: &mut Command) {
        self.apply_env_ex(cmd, false);
    }

    /// Apply askpass env with control over interactive mode.
    pub fn apply_env_ex(&self, cmd: &mut Command, interactive: bool) {
        cmd.env("SSH_ASKPASS", self.askpass_value());
        cmd.env("DISPLAY", ":0");
        if !interactive {
            cmd.env("SSH_ASKPASS_REQUIRE", "force");
        }
    }

    /// Apply SSH ControlMaster arguments to an ssh/scp Command.
    pub fn apply_control_args(&self, cmd: &mut Command) {
        if let Some(ref cp) = self.control_path {
            cmd.arg("-o").arg(format!("ControlPath={}", cp.display()));
            cmd.arg("-o").arg("ControlMaster=auto");
            cmd.arg("-o").arg("ControlPersist=300");
        }
    }

    /// Get SSH control options as a string fragment for embedding in
    /// `-e` flags (rsync) or shell pipeline commands (tar|ssh).
    pub fn control_opts_str(&self) -> String {
        if let Some(ref cp) = self.control_path {
            format!(
                " -o ControlPath={} -o ControlMaster=auto -o ControlPersist=300",
                cp.display()
            )
        } else {
            String::new()
        }
    }

    pub fn cleanup(&self) {
        let _ = fs::remove_file(&self.path);
    }

    /// Shut down the ControlMaster connection and remove socket file.
    fn cleanup_control_master(&self) {
        if let (Some(ref cp), Some(ref target), Some(port)) =
            (&self.control_path, &self.control_target, self.control_port)
        {
            let _ = Command::new("ssh")
                .arg("-O").arg("exit")
                .arg("-o").arg(format!("ControlPath={}", cp.display()))
                .arg("-p").arg(port.to_string())
                .arg(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_file(cp);
        }
    }
}

impl Drop for AskpassHelper {
    fn drop(&mut self) {
        self.cleanup_control_master();
        self.cleanup();
    }
}

/// Check SSH connectivity to a server and measure latency.
/// Connects via TCP, then reads the SSH banner to verify it's a real SSH server.
/// This avoids false positives from DNS hijacking / proxy virtual IPs.
pub fn check_latency(host: &str, port: u16) -> ConnectivityResult {
    use std::io::Read;

    let addr_str = format!("{}:{}", host, port);
    let addrs: Vec<_> = match addr_str.to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return ConnectivityResult::Failed,
    };

    if addrs.is_empty() {
        return ConnectivityResult::Failed;
    }

    let timeout = Duration::from_secs(3);
    let start = Instant::now();

    let mut stream = match TcpStream::connect_timeout(&addrs[0], timeout) {
        Ok(s) => s,
        Err(_) => return ConnectivityResult::Failed,
    };

    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));

    let mut buf = [0u8; 64];
    match stream.read(&mut buf) {
        Ok(n) if n >= 4 => {
            if buf[..4] == *b"SSH-" {
                let elapsed = start.elapsed().as_millis() as u64;
                ConnectivityResult::Ok(elapsed)
            } else {
                ConnectivityResult::Failed
            }
        }
        _ => ConnectivityResult::Failed,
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
    pub fn run(
        &self,
        remote_cmd: &str,
        interactive_tty: bool,
        capture_output: bool,
    ) -> Result<CommandOutput> {
        let mut cmd = Command::new("ssh");

        self.askpass.apply_env_ex(&mut cmd, interactive_tty);
        self.askpass.apply_control_args(&mut cmd);

        cmd.arg("-p").arg(self.server.port.to_string());

        if interactive_tty {
            cmd.arg("-t");
        }

        cmd.arg(format!("{}@{}", self.server.username, self.server.host));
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
pub fn test_connection(server: &ServerConfig, askpass: &AskpassHelper) -> Result<()> {
    let target = format!("{}@{}", server.username, server.host);

    // Phase 1: Host key checking (interactive, password disabled)
    // stderr is piped to filter out expected "Permission denied" from no-password mode.
    // Host key prompts still work via /dev/tty on Unix.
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
    phase1.stdout(Stdio::piped());
    phase1.stderr(Stdio::piped());

    let output1 = phase1.output().context("Failed to execute SSH for host key check")?;
    let stderr1 = String::from_utf8_lossy(&output1.stderr);

    // Show stderr lines that are NOT about expected auth denial (e.g., host key warnings)
    for line in stderr1.lines() {
        let lower = line.to_lowercase();
        if !lower.contains("permission denied") && !line.trim().is_empty() {
            eprintln!("{}", line);
        }
    }

    // If phase 1 failed due to host key rejection (user said "no"), abort early
    if !output1.status.success() {
        let stderr_lower = stderr1.to_lowercase();
        if stderr_lower.contains("host key verification failed") {
            bail!(
                "\u{2717} Host key verification failed.\n  \
                 The server's host key was rejected. Please check your known_hosts."
            );
        }
        // "Permission denied" here is expected — no key-based auth, that's fine
    }

    if output1.status.success() {
        println!("Host key verified (key-based auth available).");
    }

    // Phase 2: Authenticated connection with askpass
    println!("Authenticating...");
    let mut phase2 = Command::new("ssh");
    askpass.apply_env(&mut phase2);
    phase2
        .arg("-o").arg("StrictHostKeyChecking=yes")
        .arg("-p").arg(server.port.to_string())
        .arg(&target)
        .arg("echo husync-connected");
    phase2.stdin(Stdio::null());
    phase2.stdout(Stdio::piped());
    phase2.stderr(Stdio::piped());

    let output2 = phase2.output().context("Failed to execute SSH authentication")?;
    let stdout = String::from_utf8_lossy(&output2.stdout);
    let stderr = String::from_utf8_lossy(&output2.stderr);

    if stdout.contains("husync-connected") {
        println!(
            "{}",
            console::style("Connected successfully!").green()
        );
        return Ok(());
    }

    let stderr_lower = stderr.to_lowercase();
    if stderr_lower.contains("permission denied") {
        bail!(
            "\u{2717} Authentication failed: Permission denied.\n  \
             Please check your password and try again."
        );
    } else if stderr_lower.contains("connection refused") {
        bail!(
            "\u{2717} Connection refused by {}:{}.\n  \
             Please check the hostname and port.",
            server.host, server.port
        );
    } else if stderr_lower.contains("connection timed out") || stderr_lower.contains("timed out") {
        bail!(
            "\u{2717} Connection timed out to {}:{}.\n  \
             The server may be unreachable.",
            server.host, server.port
        );
    } else if stderr_lower.contains("no route to host") {
        bail!(
            "\u{2717} No route to host {}:{}.\n  \
             Please check your network and server address.",
            server.host, server.port
        );
    } else {
        bail!(
            "\u{2717} SSH connection failed.\n  \
             Host: {}:{}\n  User: {}\n  \
             SSH error: {}",
            server.host,
            server.port,
            server.username,
            stderr.trim()
        );
    }
}
