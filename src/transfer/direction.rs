use anyhow::Result;
use dialoguer::Select;

use crate::config::ServerConfig;
use crate::ssh::{AskpassHelper, SshRunner};
use crate::utils::shell_escape_remote;

#[derive(Debug, Clone)]
pub enum TransferDirection {
    // NOTE: This enum is used throughout the codebase.
    // The helper functions below are kept for potential non-dashboard usage.
    /// Local files → Remote folder
    Upload {
        local_paths: Vec<String>,
        remote_dest: String,
    },
    /// Remote files → Local folder
    Download {
        remote_paths: Vec<String>,
        local_dest: String,
    },
}

#[allow(dead_code)]
enum SelectionKind {
    SingleFolder(String),
    HasFiles(Vec<String>),
}

#[allow(dead_code)]
fn classify_local(paths: &[String]) -> SelectionKind {
    if paths.len() == 1 {
        let p = &paths[0];
        if std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false) {
            return SelectionKind::SingleFolder(p.clone());
        }
    }
    SelectionKind::HasFiles(paths.to_vec())
}

#[allow(dead_code)]
fn classify_remote(
    paths: &[String],
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<SelectionKind> {
    if paths.len() == 1 {
        let p = &paths[0];
        let runner = SshRunner::new(server, askpass);
        let cmd = format!(
            "test -d {} && echo DIR || echo FILE",
            shell_escape_remote(p)
        );
        let output = runner.run(&cmd, false, true)?;
        if output.stdout.trim() == "DIR" {
            return Ok(SelectionKind::SingleFolder(p.clone()));
        }
    }
    Ok(SelectionKind::HasFiles(paths.to_vec()))
}

#[allow(dead_code)]
pub fn determine_direction(
    local_paths: &[String],
    remote_paths: &[String],
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<Option<TransferDirection>> {
    let local_kind = classify_local(local_paths);
    let remote_kind = classify_remote(remote_paths, server, askpass)?;

    match (&local_kind, &remote_kind) {
        (SelectionKind::HasFiles(files), SelectionKind::SingleFolder(dest)) => {
            // Auto: Local → Remote
            println!(
                "Auto-detected: local files will be sent to the remote folder."
            );
            let reselect = dialoguer::Confirm::new()
                .with_prompt("Re-select?")
                .default(false)
                .interact()
                .unwrap_or(false);
            if reselect {
                return Ok(None);
            }
            Ok(Some(TransferDirection::Upload {
                local_paths: files.clone(),
                remote_dest: dest.clone(),
            }))
        }
        (SelectionKind::SingleFolder(dest), SelectionKind::HasFiles(files)) => {
            // Auto: Remote → Local
            println!(
                "Auto-detected: remote files will be downloaded to the local folder."
            );
            let reselect = dialoguer::Confirm::new()
                .with_prompt("Re-select?")
                .default(false)
                .interact()
                .unwrap_or(false);
            if reselect {
                return Ok(None);
            }
            Ok(Some(TransferDirection::Download {
                remote_paths: files.clone(),
                local_dest: dest.clone(),
            }))
        }
        (SelectionKind::SingleFolder(local_folder), SelectionKind::SingleFolder(remote_folder)) => {
            // Ask user
            let items = vec![
                format!("Upload: local → remote"),
                format!("Download: remote → local"),
            ];
            let selection = Select::new()
                .with_prompt("Both selections are folders. Choose transfer direction")
                .items(&items)
                .default(0)
                .interact()
                .unwrap_or(0);

            match selection {
                0 => Ok(Some(TransferDirection::Upload {
                    local_paths: vec![local_folder.clone()],
                    remote_dest: remote_folder.clone(),
                })),
                _ => Ok(Some(TransferDirection::Download {
                    remote_paths: vec![remote_folder.clone()],
                    local_dest: local_folder.clone(),
                })),
            }
        }
        (SelectionKind::HasFiles(_), SelectionKind::HasFiles(_)) => {
            eprintln!(
                "{}",
                console::style(
                    "Both sides have files selected but neither is a single destination folder. Please re-select."
                ).red()
            );
            Ok(None)
        }
    }
}
