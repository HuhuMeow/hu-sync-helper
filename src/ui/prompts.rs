use anyhow::{Context, Result};
use console::style;
use dialoguer::{Input, Password, Select};
use std::thread;

use crate::config::{ConfigStore, ServerConfig};
use crate::ssh::{check_latency, ConnectivityResult};

/// Truncate a server label to fit within max_len characters.
fn truncate_label(label: &str, max_len: usize) -> String {
    if label.len() <= max_len {
        return label.to_string();
    }
    // Find the @, truncate the host portion, keep :port
    if let Some(at_pos) = label.find('@') {
        if let Some(colon_pos) = label.rfind(':') {
            let prefix = &label[..at_pos + 1]; // "user@"
            let suffix = &label[colon_pos..]; // ":port"
            let available = max_len.saturating_sub(prefix.len() + suffix.len() + 3); // 3 for "..."
            if available > 0 {
                let host = &label[at_pos + 1..colon_pos];
                let truncated_host = &host[..available.min(host.len())];
                return format!("{}{}...{}", prefix, truncated_host, suffix);
            }
        }
    }
    // Fallback: just truncate with ...
    format!("{}...", &label[..max_len.saturating_sub(3)])
}

/// Display the server selection menu with latency indicators.
pub fn select_server(store: &ConfigStore) -> Result<ServerConfig> {
    let servers = store.load()?;

    if servers.is_empty() {
        println!("No saved servers. Let's add one.");
        return add_new_server(store);
    }

    // Check connectivity in parallel
    println!("Checking server connectivity...");
    let handles: Vec<_> = servers
        .iter()
        .map(|s| {
            let host = s.host.clone();
            let port = s.port;
            thread::spawn(move || check_latency(&host, port))
        })
        .collect();

    let latencies: Vec<ConnectivityResult> = handles
        .into_iter()
        .map(|h| h.join().unwrap_or(ConnectivityResult::Failed))
        .collect();

    // Clear the "Checking..." message by moving up
    print!("\x1b[1A\x1b[2K");

    // Build display items with aligned latency
    const LABEL_COL: usize = 35;
    let mut items: Vec<String> = Vec::new();
    for (i, (server, lat)) in servers.iter().zip(latencies.iter()).enumerate() {
        let label = truncate_label(&server.display_string(), LABEL_COL);
        let padding = LABEL_COL.saturating_sub(label.len()) + 2;
        let lat_str = match lat {
            ConnectivityResult::Ok(ms) => {
                let ms_text = format!("{}ms", ms);
                if *ms < 100 {
                    style(ms_text).green().to_string()
                } else if *ms <= 300 {
                    style(ms_text).yellow().to_string()
                } else {
                    style(ms_text).red().to_string()
                }
            }
            ConnectivityResult::Failed => style("\u{00d7}").red().to_string(),
        };
        items.push(format!(
            "{}. {}{}{}",
            i + 1,
            label,
            " ".repeat(padding),
            lat_str,
        ));
    }
    items.push("+  Add a new server".to_string());

    println!("Recent servers:");
    let selection = Select::new()
        .items(&items)
        .default(0)
        .interact()
        .context("Server selection cancelled")?;

    if selection < servers.len() {
        let s = &servers[selection];
        store.add_or_update(&s.username, &s.host, s.port)
    } else {
        add_new_server(store)
    }
}

fn add_new_server(store: &ConfigStore) -> Result<ServerConfig> {
    let host: String = Input::new()
        .with_prompt("Server address (hostname or IP)")
        .interact_text()
        .context("Failed to read server address")?;

    let port: String = Input::new()
        .with_prompt("SSH port")
        .default("22".to_string())
        .interact_text()
        .context("Failed to read port")?;

    let port: u16 = port.parse().context("Invalid port number")?;

    let username: String = Input::new()
        .with_prompt("Username")
        .interact_text()
        .context("Failed to read username")?;

    store.add_or_update(&username, &host, port)
}

/// Prompt for the SSH password (hidden input).
pub fn prompt_password() -> Result<String> {
    let password = Password::new()
        .with_prompt("SSH password")
        .interact()
        .context("Failed to read password")?;
    Ok(password)
}
