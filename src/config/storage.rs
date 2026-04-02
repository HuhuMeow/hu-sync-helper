use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const MAX_SERVERS: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub username: String,
    pub host: String,
    pub port: u16,
    pub last_used: DateTime<Utc>,
}

impl ServerConfig {
    pub fn display_string(&self) -> String {
        format!("{}@{}:{}", self.username, self.host, self.port)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ConfigFile {
    servers: Vec<ServerConfig>,
}

pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new() -> Result<Self> {
        let config_dir = Self::config_dir()?;
        fs::create_dir_all(&config_dir)
            .with_context(|| format!("Failed to create config directory: {}", config_dir.display()))?;
        Ok(Self {
            path: config_dir.join("servers.json"),
        })
    }

    fn config_dir() -> Result<PathBuf> {
        let base = dirs::config_dir()
            .context("Could not determine config directory for your platform")?;
        Ok(base.join("husync"))
    }

    pub fn load(&self) -> Result<Vec<ServerConfig>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&self.path)
            .with_context(|| format!("Failed to read config file: {}", self.path.display()))?;
        let config: ConfigFile = serde_json::from_str(&content)
            .with_context(|| "Failed to parse config file")?;
        let mut servers = config.servers;
        servers.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        servers.truncate(MAX_SERVERS);
        Ok(servers)
    }

    pub fn save(&self, servers: &[ServerConfig]) -> Result<()> {
        let mut sorted = servers.to_vec();
        sorted.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        sorted.truncate(MAX_SERVERS);
        let config = ConfigFile { servers: sorted };
        let content = serde_json::to_string_pretty(&config)
            .context("Failed to serialize config")?;
        fs::write(&self.path, content)
            .with_context(|| format!("Failed to write config file: {}", self.path.display()))?;
        Ok(())
    }

    pub fn add_or_update(&self, username: &str, host: &str, port: u16) -> Result<ServerConfig> {
        let mut servers = self.load()?;

        let now = Utc::now();
        if let Some(existing) = servers.iter_mut().find(|s| {
            s.username == username && s.host == host && s.port == port
        }) {
            existing.last_used = now;
        } else {
            servers.push(ServerConfig {
                username: username.to_string(),
                host: host.to_string(),
                port,
                last_used: now,
            });
        }

        self.save(&servers)?;

        Ok(servers
            .into_iter()
            .find(|s| s.username == username && s.host == host && s.port == port)
            .unwrap())
    }
}
