use anyhow::Result;
use console::style;

use crate::ssh::{AskpassHelper, SshRunner};
use crate::config::ServerConfig;

/// Check if yazi is installed locally. Returns Ok(()) if found, exits with message if not.
pub fn check_local_yazi() -> Result<()> {
    if which::which("yazi").is_ok() {
        return Ok(());
    }

    eprintln!("husync requires 'yazi' to be installed.");
    eprintln!();
    eprintln!("Install yazi:");
    eprintln!("  macOS:      brew install yazi");
    eprintln!("  Linux:");
    eprintln!("    apt:      Currently not supported...");
    eprintln!("    dnf:      sudo dnf install yazi");
    eprintln!("    pacman:   sudo pacman -S yazi");
    eprintln!("  Windows:    scoop install yazi  OR  winget install yazi");
    eprintln!();
    eprintln!(
        "  {}",
        style("If you're on Ubuntu, try: sudo snap install yazi --classic").green()
    );
    eprintln!();
    eprintln!("  For more options, see: https://yazi-rs.github.io/docs/installation");
    eprintln!();
    eprintln!("After installing, run 'husync' again.");

    std::process::exit(1);
}

/// Check if yazi is installed on the remote server.
pub fn check_remote_yazi(
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<()> {
    let runner = SshRunner::new(server, askpass);
    let output = runner.run("which yazi", false, true)?;

    if output.success && !output.stdout.trim().is_empty() {
        return Ok(());
    }

    eprintln!();
    eprintln!(
        "yazi is not installed on the remote server ({}).",
        server.display_string()
    );
    eprintln!();
    eprintln!("To install yazi, SSH into the server and run one of:");
    eprintln!("  dnf:      sudo dnf install yazi");
    eprintln!("  pacman:   sudo pacman -S yazi");
    eprintln!("  Ubuntu:   sudo snap install yazi --classic");
    eprintln!();
    eprintln!("  For more options, see: https://yazi-rs.github.io/docs/installation");
    eprintln!();
    eprintln!(
        "  {}",
        style(format!(
            "Quick connect:  ssh -p {} {}@{}",
            server.port, server.username, server.host
        )).cyan()
    );
    eprintln!();
    eprintln!("After installing yazi on the server, run 'husync' again.");

    std::process::exit(1);
}
