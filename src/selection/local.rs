use anyhow::{Context, Result};
use console::style;
use dialoguer::Confirm;
use std::fs;
use std::process::{Command, Stdio};

/// Run yazi locally and return the list of selected paths.
pub fn select_local_files() -> Result<Vec<String>> {
    loop {
        let chooser_file = std::env::temp_dir().join("husync_local_choice");

        // Clean up any previous chooser file
        let _ = fs::remove_file(&chooser_file);

        println!(
            "{}",
            style("Select files in yazi, then press 'q' to confirm and exit.").cyan()
        );

        let status = Command::new("yazi")
            .arg("--chooser-file")
            .arg(&chooser_file)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .context("Failed to launch yazi")?;

        if !status.success() {
            eprintln!("{}", style("yazi exited with an error.").red());
        }

        // Read selections
        if chooser_file.exists() {
            let content = fs::read_to_string(&chooser_file)
                .context("Failed to read yazi selection file")?;
            let _ = fs::remove_file(&chooser_file);

            let paths: Vec<String> = content
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.to_string())
                .collect();

            if !paths.is_empty() {
                return Ok(paths);
            }
        }

        // No selection
        eprintln!("{}", style("No files selected.").yellow());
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
