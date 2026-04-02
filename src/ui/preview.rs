use anyhow::Result;
use console::{style, Term};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    terminal::{disable_raw_mode, enable_raw_mode},
};
use std::collections::HashSet;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

use crate::config::ServerConfig;
use crate::ssh::{AskpassHelper, SshRunner};
use crate::transfer::direction::TransferDirection;
use crate::utils::{format_bytes, shell_escape_remote};

/// Result of the interactive preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PreviewAction {
    /// User pressed Enter — proceed with transfer.
    Confirm,
    /// User pressed Esc — go back to file selection.
    Cancel,
}

// ── Fixed column widths ──────────────────────────────────────────────
const SRC_COL: usize = 20;
const ARROW_COL: usize = 10;
const DST_COL: usize = 20;
const TAG_COL: usize = 8;

/// Check which file names already exist at the remote destination.
fn check_existing_remote(
    dst_path: &str,
    file_names: &[String],
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> HashSet<String> {
    let runner = SshRunner::new(server, askpass);
    let cmd = format!("ls -1a {} 2>/dev/null", shell_escape_remote(dst_path));
    let output = runner.run(&cmd, false, true).ok();
    let mut existing = HashSet::new();
    if let Some(out) = output {
        let remote_entries: HashSet<String> =
            out.stdout.lines().map(|l| l.trim().to_string()).collect();
        for name in file_names {
            if remote_entries.contains(name) {
                existing.insert(name.clone());
            }
        }
    }
    existing
}

/// Check which file names already exist at the local destination.
fn check_existing_local(dst_path: &str, file_names: &[String]) -> HashSet<String> {
    let mut existing = HashSet::new();
    let dst = Path::new(dst_path);
    for name in file_names {
        if dst.join(name).exists() {
            existing.insert(name.clone());
        }
    }
    existing
}

/// Truncate a string to fit within `max_width` display columns,
/// appending "…" if truncated.  Correctly handles CJK characters.
fn truncate_to_width(s: &str, max_width: usize) -> String {
    let w = UnicodeWidthStr::width(s);
    if w <= max_width {
        return s.to_string();
    }
    if max_width <= 1 {
        return "\u{2026}".to_string();
    }
    let target = max_width - 1;
    let mut cur = 0usize;
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if cur + cw > target {
            break;
        }
        cur += cw;
        end = i + ch.len_utf8();
    }
    format!("{}\u{2026}", &s[..end])
}

/// Pad a string with trailing spaces so its display width reaches `target`.
fn pad_to_width(s: &str, target: usize) -> String {
    let w = UnicodeWidthStr::width(s);
    if w >= target {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(target - w))
    }
}

/// Compute total byte size for a set of local paths.
fn local_total_size(paths: &[String]) -> u64 {
    let mut total = 0u64;
    for p in paths {
        total += walk_size(Path::new(p));
    }
    total
}

fn walk_size(path: &Path) -> u64 {
    if path.is_file() {
        return path.metadata().map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            let ft = e.file_type().unwrap_or_else(|_| {
                std::fs::symlink_metadata(e.path())
                    .unwrap()
                    .file_type()
            });
            if ft.is_dir() {
                total += walk_size(&e.path());
            } else {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// Show the minimalist transfer preview and wait for Enter / Esc.
///
/// `method_name` — e.g. "rsync", "scp", "tar | ssh"
/// `command_display` — the full shell command string (no secrets)
///
/// Returns `PreviewAction::Confirm` to proceed, `PreviewAction::Cancel` to go back.
pub fn show_preview(
    direction: &TransferDirection,
    server: &ServerConfig,
    askpass: &AskpassHelper,
    method_name: &str,
    command_display: &str,
) -> Result<PreviewAction> {
    let term = Term::stdout();
    let (_, term_width) = term.size();
    let line_width = (term_width as usize).min(SRC_COL + ARROW_COL + DST_COL + TAG_COL + 4);

    // ── Gather data ──────────────────────────────────────────────────
    let (src_label, dst_label, src_paths, dst_path, arrow_str) = match direction {
        TransferDirection::Upload {
            local_paths,
            remote_dest,
        } => {
            let dst_short = Path::new(remote_dest)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| remote_dest.clone());
            (
                "SOURCE (Local)".to_string(),
                format!("DESTINATION (Remote: {})", dst_short),
                local_paths.clone(),
                remote_dest.clone(),
                "\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{25ba}",
            )
        }
        TransferDirection::Download {
            remote_paths,
            local_dest,
        } => {
            let dst_short = Path::new(local_dest)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| local_dest.clone());
            (
                "SOURCE (Remote)".to_string(),
                format!("DESTINATION (Local: {})", dst_short),
                remote_paths.clone(),
                local_dest.clone(),
                "\u{25c4}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}",
            )
        }
    };

    let file_names: Vec<String> = src_paths
        .iter()
        .map(|p| {
            Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone())
        })
        .collect();

    let existing = match direction {
        TransferDirection::Upload { .. } => {
            check_existing_remote(&dst_path, &file_names, server, askpass)
        }
        TransferDirection::Download { .. } => check_existing_local(&dst_path, &file_names),
    };

    let has_sync = !existing.is_empty();

    let total_size = match direction {
        TransferDirection::Upload { local_paths, .. } => local_total_size(local_paths),
        TransferDirection::Download { .. } => 0,
    };

    let divider = "\u{2500}".repeat(line_width);

    // ── Render ───────────────────────────────────────────────────────
    println!();
    println!("  {}", style("TRANSFER PREVIEW").bold());
    println!("  {}", divider);

    // Column headers
    let src_hdr = truncate_to_width(&src_label, SRC_COL);
    let dst_hdr = truncate_to_width(&dst_label, DST_COL + TAG_COL);
    println!(
        "  {}{}{}",
        pad_to_width(&src_hdr, SRC_COL),
        pad_to_width("", ARROW_COL),
        dst_hdr,
    );
    println!();

    // File rows
    for name in &file_names {
        let src_cell = truncate_to_width(name, SRC_COL);
        let dst_cell = truncate_to_width(name, DST_COL);

        let tag_styled = if existing.contains(name) {
            style("[SYNC]").yellow().to_string()
        } else {
            style("[NEW]").green().to_string()
        };

        let src_padded = pad_to_width(&src_cell, SRC_COL);
        let arrow_padded = pad_to_width(arrow_str, ARROW_COL);
        let dst_padded = pad_to_width(&dst_cell, DST_COL);

        println!(
            "  {}{}{}{}",
            src_padded, arrow_padded, dst_padded, tag_styled,
        );
    }

    // Bottom divider
    println!("  {}", divider);

    // Footer: total info + key hints
    let total_str = if total_size > 0 {
        format!(
            "Total: {} files ({})",
            file_names.len(),
            format_bytes(total_size)
        )
    } else {
        format!("Total: {} files", file_names.len())
    };

    let hint_col = UnicodeWidthStr::width(total_str.as_str()) + 6; // left padding for key hints
    println!(
        "  {}    {}  {}",
        style(&total_str).dim(),
        style("[Enter]").green().bold(),
        style("Confirm").green(),
    );
    println!(
        "  {}{}  {}",
        " ".repeat(hint_col - 2),
        style("[Esc]").red().bold(),
        style("Cancel").red(),
    );

    // Overwrite warning
    if has_sync {
        println!();
        println!(
            "  {}",
            style("Warning: Some files already exist at the destination. Proceeding will overwrite them.")
                .yellow()
        );
    }

    // Transfer details
    println!();
    println!(
        "  Transfer method: {}",
        style(method_name).cyan()
    );
    println!(
        "  Command: {}",
        style(command_display).dim()
    );
    println!();

    // ── Event loop: wait for Enter or Esc ────────────────────────────
    enable_raw_mode()?;
    let action = loop {
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Enter => break PreviewAction::Confirm,
                KeyCode::Esc => break PreviewAction::Cancel,
                _ => {}
            }
        }
    };
    disable_raw_mode()?;

    Ok(action)
}
