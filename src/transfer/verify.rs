use anyhow::Result;
use console::style;
use std::path::Path;

use crate::config::ServerConfig;
use crate::ssh::{AskpassHelper, SshRunner};
use crate::transfer::direction::TransferDirection;
use crate::utils::{format_bytes, format_number, shell_escape_remote};

/// Detect remote OS (Linux vs macOS) for stat command differences.
fn detect_remote_os(runner: &SshRunner) -> Result<String> {
    let output = runner.run("uname", false, true)?;
    Ok(output.stdout.trim().to_string())
}

/// Get remote file size.
fn remote_file_size(runner: &SshRunner, path: &str, remote_os: &str) -> Result<u64> {
    let cmd = if remote_os == "Darwin" {
        format!("stat -f %z {}", shell_escape_remote(path))
    } else {
        format!("stat -c %s {}", shell_escape_remote(path))
    };
    let output = runner.run(&cmd, false, true)?;
    let size: u64 = output.stdout.trim().parse().unwrap_or(0);
    Ok(size)
}

/// Get remote directory stats (file count and total size).
fn remote_dir_stats(runner: &SshRunner, path: &str) -> Result<(u64, u64)> {
    let count_cmd = format!(
        "find {} -type f | wc -l",
        shell_escape_remote(path)
    );
    let count_output = runner.run(&count_cmd, false, true)?;
    let count: u64 = count_output.stdout.trim().parse().unwrap_or(0);

    // du -sb may not work on macOS, try du -s first
    let size_cmd = format!(
        "du -sb {} 2>/dev/null || du -sk {} | awk '{{print $1 * 1024}}'",
        shell_escape_remote(path),
        shell_escape_remote(path),
    );
    let size_output = runner.run(&size_cmd, false, true)?;
    let size: u64 = size_output
        .stdout
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    Ok((count, size))
}

/// Get local directory stats (file count and total size).
fn local_dir_stats(path: &str) -> Result<(u64, u64)> {
    let mut count = 0u64;
    let mut size = 0u64;
    walk_dir(Path::new(path), &mut count, &mut size)?;
    Ok((count, size))
}

fn walk_dir(path: &Path, count: &mut u64, size: &mut u64) -> Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_dir() {
                walk_dir(&entry.path(), count, size)?;
            } else if ft.is_file() {
                *count += 1;
                *size += entry.metadata()?.len();
            }
        }
    } else if path.is_file() {
        *count += 1;
        *size += path.metadata()?.len();
    }
    Ok(())
}

/// Verify the transfer by comparing sizes.
pub fn verify_transfer(
    direction: &TransferDirection,
    server: &ServerConfig,
    askpass: &AskpassHelper,
    is_single_file: bool,
) -> Result<()> {
    let runner = SshRunner::new(server, askpass);

    if is_single_file {
        verify_single_file(direction, &runner)?;
    } else {
        verify_directory(direction, &runner)?;
    }

    Ok(())
}

fn verify_single_file(direction: &TransferDirection, runner: &SshRunner) -> Result<()> {
    let remote_os = detect_remote_os(runner)?;

    let (local_path, remote_path) = match direction {
        TransferDirection::Upload { local_paths, remote_dest } => {
            let filename = Path::new(&local_paths[0])
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let remote = format!("{}/{}", remote_dest.trim_end_matches('/'), filename);
            (local_paths[0].clone(), remote)
        }
        TransferDirection::Download { remote_paths, local_dest } => {
            let filename = Path::new(&remote_paths[0])
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let local = format!("{}/{}", local_dest.trim_end_matches('/'), filename);
            (local, remote_paths[0].clone())
        }
    };

    let local_size = std::fs::metadata(&local_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let remote_size = remote_file_size(runner, &remote_path, &remote_os)?;

    if local_size == remote_size {
        println!(
            "{}",
            style(format!(
                "\u{2713} Verification passed: file size matches ({})",
                format_bytes(local_size)
            ))
            .green()
        );
    } else {
        eprintln!(
            "{}",
            style(format!(
                "\u{26a0} Verification warning: size mismatch.\n  \
                 Source: {}\n  \
                 Dest:   {}\n  \
                 This may indicate an incomplete transfer. Please check manually.",
                format_bytes(local_size),
                format_bytes(remote_size),
            ))
            .yellow()
        );
    }

    Ok(())
}

fn verify_directory(direction: &TransferDirection, runner: &SshRunner) -> Result<()> {
    // For directory transfers, the source item (e.g. "src/") is placed *inside*
    // the destination folder.  We must verify the specific sub-path, not the
    // entire destination root.
    let (local_stats, remote_stats) = match direction {
        TransferDirection::Upload { local_paths, remote_dest } => {
            let src = &local_paths[0];
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let actual_remote = format!("{}/{}", remote_dest.trim_end_matches('/'), name);

            let local = local_dir_stats(src)?;
            let remote = remote_dir_stats(runner, &actual_remote)?;
            (local, remote)
        }
        TransferDirection::Download { remote_paths, local_dest } => {
            let src = &remote_paths[0];
            let name = Path::new(src)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let actual_local = format!("{}/{}", local_dest.trim_end_matches('/'), name);

            let remote = remote_dir_stats(runner, src)?;
            let local = local_dir_stats(&actual_local)?;
            (local, remote)
        }
    };

    let (src_count, src_size) = local_stats;
    let (dst_count, dst_size) = remote_stats;

    if src_count == dst_count && (src_size as i64 - dst_size as i64).unsigned_abs() < 4096 {
        println!(
            "{}",
            style(format!(
                "\u{2713} Verification passed: {} files, {} total",
                format_number(src_count),
                format_bytes(src_size),
            ))
            .green()
        );
    } else {
        eprintln!(
            "{}",
            style(format!(
                "\u{26a0} Verification warning: size mismatch.\n  \
                 Source: {} files, {}\n  \
                 Dest:   {} files, {}\n  \
                 This may indicate an incomplete transfer. Please check manually.",
                format_number(src_count),
                format_bytes(src_size),
                format_number(dst_count),
                format_bytes(dst_size),
            ))
            .yellow()
        );
    }

    Ok(())
}
