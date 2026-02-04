//! Configuration handling for the UDP proxy
//!
//! Supports loading configuration from TOML files or environment variables.

use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

/// Configuration errors
#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Failed to read config file: {0}")]
    IoError(#[from] std::io::Error),

    #[error("Failed to parse config file: {0}")]
    ParseError(#[from] toml::de::Error),

    #[error("Invalid configuration: {0}")]
    ValidationError(String),
}

/// Main configuration structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Proxy configurations (can have multiple)
    pub proxies: Vec<ProxyConfig>,

    /// Global logging configuration
    #[serde(default)]
    pub logging: LoggingConfig,
}

/// Configuration for a single proxy instance
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// Address to listen on (e.g., "0.0.0.0:5000")
    pub listen_addr: String,

    /// Upstream address to forward packets to (e.g., "127.0.0.1:25565")
    pub upstream_addr: String,

    /// Session timeout in seconds (default: 60)
    #[serde(default)]
    pub session_timeout_secs: Option<u64>,
}

/// Logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Log level (trace, debug, info, warn, error)
    #[serde(default = "default_log_level")]
    pub level: String,

    /// Enable JSON logging format
    #[serde(default)]
    pub json: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            json: false,
        }
    }
}

fn default_log_level() -> String {
    "info".to_string()
}

impl Config {
    /// Load configuration from a TOML file
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, ConfigError> {
        let contents = std::fs::read_to_string(path)?;
        let config: Config = toml::from_str(&contents)?;
        config.validate()?;
        Ok(config)
    }

    /// Load configuration from a TOML string
    pub fn from_str(s: &str) -> Result<Self, ConfigError> {
        let config: Config = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
    }

    /// Create a configuration from environment variables
    ///
    /// Supported variables:
    /// - SPP_LISTEN_ADDR: Listen address (required)
    /// - SPP_UPSTREAM_ADDR: Upstream address (required)
    /// - SPP_SESSION_TIMEOUT: Session timeout in seconds (optional)
    /// - SPP_LOG_LEVEL: Log level (optional, default: info)
    pub fn from_env() -> Result<Self, ConfigError> {
        let listen_addr = std::env::var("SPP_LISTEN_ADDR")
            .map_err(|_| ConfigError::ValidationError("SPP_LISTEN_ADDR not set".to_string()))?;

        let upstream_addr = std::env::var("SPP_UPSTREAM_ADDR")
            .map_err(|_| ConfigError::ValidationError("SPP_UPSTREAM_ADDR not set".to_string()))?;

        let session_timeout_secs = std::env::var("SPP_SESSION_TIMEOUT")
            .ok()
            .and_then(|v| v.parse().ok());

        let log_level = std::env::var("SPP_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());

        let config = Config {
            proxies: vec![ProxyConfig {
                listen_addr,
                upstream_addr,
                session_timeout_secs,
            }],
            logging: LoggingConfig {
                level: log_level,
                json: std::env::var("SPP_LOG_JSON").is_ok(),
            },
        };

        config.validate()?;
        Ok(config)
    }

    /// Validate the configuration
    fn validate(&self) -> Result<(), ConfigError> {
        if self.proxies.is_empty() {
            return Err(ConfigError::ValidationError(
                "At least one proxy must be configured".to_string(),
            ));
        }

        for (i, proxy) in self.proxies.iter().enumerate() {
            // Validate listen address
            if proxy.listen_addr.parse::<std::net::SocketAddr>().is_err() {
                return Err(ConfigError::ValidationError(format!(
                    "Proxy {}: Invalid listen address '{}'",
                    i, proxy.listen_addr
                )));
            }

            // Validate upstream address
            if proxy.upstream_addr.parse::<std::net::SocketAddr>().is_err() {
                return Err(ConfigError::ValidationError(format!(
                    "Proxy {}: Invalid upstream address '{}'",
                    i, proxy.upstream_addr
                )));
            }
        }

        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            proxies: vec![ProxyConfig {
                listen_addr: "0.0.0.0:5000".to_string(),
                upstream_addr: "127.0.0.1:25565".to_string(),
                session_timeout_secs: Some(60),
            }],
            logging: LoggingConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_from_str() {
        let config_str = r#"
[[proxies]]
listen_addr = "0.0.0.0:5000"
upstream_addr = "127.0.0.1:25565"
session_timeout_secs = 120

[logging]
level = "debug"
json = false
"#;

        let config = Config::from_str(config_str).unwrap();
        assert_eq!(config.proxies.len(), 1);
        assert_eq!(config.proxies[0].listen_addr, "0.0.0.0:5000");
        assert_eq!(config.proxies[0].upstream_addr, "127.0.0.1:25565");
        assert_eq!(config.proxies[0].session_timeout_secs, Some(120));
        assert_eq!(config.logging.level, "debug");
    }

    #[test]
    fn test_config_validation_invalid_listen() {
        let config_str = r#"
[[proxies]]
listen_addr = "invalid"
upstream_addr = "127.0.0.1:25565"
"#;

        let result = Config::from_str(config_str);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_no_proxies() {
        let config_str = r#"
[logging]
level = "info"
"#;

        let result = Config::from_str(config_str);
        assert!(result.is_err());
    }

    #[test]
    fn test_multiple_proxies() {
        let config_str = r#"
[[proxies]]
listen_addr = "0.0.0.0:5000"
upstream_addr = "127.0.0.1:25565"

[[proxies]]
listen_addr = "0.0.0.0:5001"
upstream_addr = "127.0.0.1:25566"
"#;

        let config = Config::from_str(config_str).unwrap();
        assert_eq!(config.proxies.len(), 2);
    }
}
