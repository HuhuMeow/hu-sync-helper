use anyhow::{Context, Result};
use console::style;
use dialoguer::Confirm;

use crate::config::ServerConfig;
use crate::ssh::{AskpassHelper, SshRunner};

/// Run yazi on the remote server and return the list of selected paths.
pub fn select_remote_files(
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<Vec<String>> {
    let runner = SshRunner::new(server, askpass);

    loop {
        // Clean up any previous chooser file on remote
        let _ = runner.run("rm -f /tmp/husync_remote_choice", false, true);

        println!(
            "{}",
            style("Select files in yazi on the remote server, then press 'q' to confirm and exit.")
                .cyan()
        );

        // Run yazi interactively on the remote (needs TTY)
        let result = runner.run(
            "yazi --chooser-file /tmp/husync_remote_choice",
            true,  // interactive_tty
            false, // inherit stdio
        )?;

        if !result.success {
            eprintln!("{}", style("Remote yazi exited with an error.").red());
        }

        // Retrieve selection from remote
        let output = runner
            .run("cat /tmp/husync_remote_choice 2>/dev/null", false, true)
            .context("Failed to read remote yazi selection")?;

        // Clean up remote chooser file
        let _ = runner.run("rm -f /tmp/husync_remote_choice", false, true);

        let paths: Vec<String> = output
            .stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .collect();

        if !paths.is_empty() {
            return Ok(paths);
        }

        // No selection
        eprintln!("{}", style("No files selected on the remote server.").yellow());
        let retry = Confirm::new()
            .with_prompt("Try again?")
            .default(true)
            .interact()
            .unwrap_or(false);

        if !retry {
            std::process::exit(0);
        }
    }
}
