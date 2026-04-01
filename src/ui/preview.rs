use console::{style, Term};
use std::path::Path;

use crate::config::ServerConfig;
use crate::transfer::direction::TransferDirection;

/// Show a visual preview of the transfer.
pub fn show_preview(direction: &TransferDirection, server: &ServerConfig) {
    let term = Term::stdout();
    let (_, term_width) = term.size();
    let term_width = term_width as usize;

    // Determine source/dest labels and paths
    let (src_label, dst_label, src_paths, dst_path, arrow) = match direction {
        TransferDirection::Upload {
            local_paths,
            remote_dest,
        } => (
            "SOURCE (Local)",
            "DESTINATION (Remote)",
            local_paths.clone(),
            remote_dest.clone(),
            "\u{2500}\u{2500}\u{2500}\u{2500}\u{25ba}", // ────►
        ),
        TransferDirection::Download {
            remote_paths,
            local_dest,
        } => (
            "SOURCE (Remote)",
            "DESTINATION (Local)",
            remote_paths.clone(),
            local_dest.clone(),
            "\u{25c4}\u{2500}\u{2500}\u{2500}\u{2500}", // ◄────
        ),
    };

    let server_info = server.display_string();

    // Extract file names for display (up to 2 levels of parent)
    let file_entries: Vec<String> = src_paths
        .iter()
        .map(|p| {
            let path = Path::new(p);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone());
            name
        })
        .collect();

    // Decide layout based on terminal width
    if term_width >= 60 {
        print_side_by_side(src_label, dst_label, &src_paths, &dst_path, &file_entries, arrow, &server_info, term_width);
    } else {
        print_vertical(src_label, dst_label, &src_paths, &dst_path, &file_entries, arrow, &server_info);
    }
}

fn print_side_by_side(
    src_label: &str,
    dst_label: &str,
    src_paths: &[String],
    dst_path: &str,
    file_entries: &[String],
    arrow: &str,
    server_info: &str,
    term_width: usize,
) {
    let half = term_width.min(70) / 2;
    let full = half * 2 + 1;

    let border_top = format!("\u{2554}{}\u{2557}", "\u{2550}".repeat(full));
    let title = center_text("Transfer Preview", full);
    let title_line = format!("\u{2551}{}\u{2551}", title);
    let mid_border = format!(
        "\u{2560}{}\u{2566}{}\u{2563}",
        "\u{2550}".repeat(half),
        "\u{2550}".repeat(half)
    );
    let border_bottom = format!(
        "\u{255a}{}\u{2569}{}\u{255d}",
        "\u{2550}".repeat(half),
        "\u{2550}".repeat(half)
    );

    println!("{}", border_top);
    println!("{}", title_line);
    println!("{}", mid_border);

    // Headers
    println!(
        "\u{2551}  {}{}  \u{2551}  {}{}  \u{2551}",
        style(src_label).bold(),
        " ".repeat(half.saturating_sub(src_label.len() + 4)),
        style(dst_label).bold(),
        " ".repeat(half.saturating_sub(dst_label.len() + 4)),
    );

    // Blank line
    println!(
        "\u{2551}{}\u{2551}{}\u{2551}",
        " ".repeat(half),
        " ".repeat(half),
    );

    // Source path
    let src_display = shorten_path(&src_paths[0], half - 4);
    let dst_display = shorten_path(dst_path, half - 4);

    println!(
        "\u{2551}  {}{}  \u{2551}  {}{}  \u{2551}",
        style(&src_display).cyan(),
        " ".repeat(half.saturating_sub(src_display.len() + 4)),
        style(&dst_display).cyan(),
        " ".repeat(half.saturating_sub(dst_display.len() + 4)),
    );

    // Files with arrows
    for name in file_entries {
        let left = format!("    {} {}", name, arrow);
        let right = format!("    {}  {}", name, style("[NEW]").green());
        println!(
            "\u{2551}  {}{}  \u{2551}  {}{}  \u{2551}",
            left,
            " ".repeat(half.saturating_sub(left.len() + 4)),
            right,
            " ".repeat(half.saturating_sub(right.len() + 4)),
        );
    }

    // Blank line
    println!(
        "\u{2551}{}\u{2551}{}\u{2551}",
        " ".repeat(half),
        " ".repeat(half),
    );

    println!("{}", border_bottom);
    println!("  Server: {}", style(server_info).cyan());
    println!();
}

fn print_vertical(
    src_label: &str,
    dst_label: &str,
    src_paths: &[String],
    dst_path: &str,
    file_entries: &[String],
    arrow: &str,
    server_info: &str,
) {
    println!();
    println!("{}", style("=== Transfer Preview ===").bold());
    println!();
    println!("  {} {}", style(src_label).bold(), style("").dim());

    for (i, path) in src_paths.iter().enumerate() {
        let name = &file_entries[i];
        println!("    {} {}", name, style(format!("({})", path)).dim());
    }

    println!();
    println!("    {}", arrow);
    println!();

    println!("  {} {}", style(dst_label).bold(), style("").dim());
    println!("    {}", dst_path);
    for name in file_entries {
        println!("    {}  {}", name, style("[NEW]").green());
    }

    println!();
    println!("  Server: {}", style(server_info).cyan());
    println!();
}

fn center_text(text: &str, width: usize) -> String {
    if text.len() >= width {
        return text.to_string();
    }
    let padding = (width - text.len()) / 2;
    format!(
        "{}{}{}",
        " ".repeat(padding),
        text,
        " ".repeat(width - text.len() - padding)
    )
}

fn shorten_path(path: &str, max_len: usize) -> String {
    if path.len() <= max_len {
        return path.to_string();
    }
    // Show last max_len-3 chars with "..." prefix
    let start = path.len() - (max_len - 3);
    format!("...{}", &path[start..])
}
