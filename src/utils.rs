/// Escape a remote path for use inside an SSH command string.
/// Wraps in single quotes and escapes any embedded single quotes.
/// This is for contexts where the path goes through a remote shell (ssh, rsync -e, tar|ssh).
pub fn shell_escape_remote(path: &str) -> String {
    // Replace ' with '\'' (end quote, escaped quote, start quote)
    let escaped = path.replace('\'', "'\\''");
    format!("'{}'", escaped)
}

/// Escape a remote path for scp's remote argument (user@host:PATH).
///
/// On Unix, scp passes the remote path through the remote shell, so we
/// use the same single-quote escaping.
///
/// On Windows, OpenSSH's scp.exe does NOT pass the path through a remote
/// shell — it sends it verbatim via the SCP protocol. Single quotes become
/// part of the literal filename. Use double quotes for paths with spaces.
pub fn scp_escape_remote(path: &str) -> String {
    #[cfg(unix)]
    {
        shell_escape_remote(path)
    }
    #[cfg(windows)]
    {
        if path.contains(' ') {
            format!("\"{}\"", path)
        } else {
            path.to_string()
        }
    }
}

/// Escape a local path for use inside a shell string (e.g., tar | ssh pipelines).
/// Same escaping as remote paths since both go through shell interpretation.
pub fn shell_escape_local(path: &str) -> String {
    shell_escape_remote(path)
}

/// Format bytes into a human-readable string.
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} bytes", bytes)
    }
}

/// Format a number with comma separators.
pub fn format_number(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            result.push(',');
        }
        result.push(c);
    }
    result.chars().rev().collect()
}
