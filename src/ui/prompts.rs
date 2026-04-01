use anyhow::{Context, Result};
use dialoguer::{Input, Password, Select};

use crate::config::{ConfigStore, ServerConfig};

/// Display the server selection menu and return the chosen server config.
pub fn select_server(store: &ConfigStore) -> Result<ServerConfig> {
    let servers = store.load()?;

    if servers.is_empty() {
        println!("No saved servers. Let's add one.");
        return add_new_server(store);
    }

    // Build menu items
    let mut items: Vec<String> = servers
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}. {}", i + 1, s.display_string()))
        .collect();
    items.push("+  Add a new server".to_string());

    println!("Recent servers:");
    let selection = Select::new()
        .items(&items)
        .default(0)
        .interact()
        .context("Server selection cancelled")?;

    if selection < servers.len() {
        // Update last_used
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

    let port: u16 = port
        .parse()
        .context("Invalid port number")?;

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
