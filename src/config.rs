//! Configuration handling for the UDP proxy
//!
//! Supports loading configuration from TOML files or environment variables.

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::Path;
use std::str::FromStr;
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

    #[error("Invalid CIDR range: {0}")]
    InvalidCidr(String),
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

    /// Allowed proxy IP ranges in CIDR format (e.g., "10.0.0.0/8", "2001:db8::/32")
    /// If a packet has an SPP header but the sender IP is not in this list, the packet is dropped.
    /// If empty or not specified, all proxies are allowed (no filtering).
    #[serde(default)]
    pub allowed_proxies: Vec<String>,
}

/// Parsed allowed proxy configuration with pre-computed CIDR networks
#[derive(Debug, Clone)]
pub struct AllowedProxies {
    networks: Vec<IpNet>,
}

impl AllowedProxies {
    /// Create a new AllowedProxies from a list of CIDR strings
    pub fn from_strings(cidrs: &[String]) -> Result<Self, ConfigError> {
        let mut networks = Vec::with_capacity(cidrs.len());
        for cidr in cidrs {
            let network: IpNet = cidr
                .parse()
                .map_err(|e| ConfigError::InvalidCidr(format!("{}: {}", cidr, e)))?;
            networks.push(network);
        }
        Ok(Self { networks })
    }

    /// Check if an IP address is allowed (contained in any of the configured networks)
    /// Returns true if no networks are configured (allow all) or if the IP is in any network
    pub fn is_allowed(&self, ip: &IpAddr) -> bool {
        if self.networks.is_empty() {
            return true;
        }
        self.networks.iter().any(|net| net.contains(ip))
    }

    /// Returns true if no filtering is configured (allow all)
    pub fn is_empty(&self) -> bool {
        self.networks.is_empty()
    }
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
        contents.parse()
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

        let allowed_proxies: Vec<String> = std::env::var("SPP_ALLOWED_PROXIES")
            .ok()
            .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();

        let log_level = std::env::var("SPP_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());

        let config = Config {
            proxies: vec![ProxyConfig {
                listen_addr,
                upstream_addr,
                session_timeout_secs,
                allowed_proxies,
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

            for cidr in &proxy.allowed_proxies {
                if cidr.parse::<IpNet>().is_err() {
                    return Err(ConfigError::InvalidCidr(format!(
                        "Proxy {}: Invalid CIDR range '{}'",
                        i, cidr
                    )));
                }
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
                allowed_proxies: Vec::new(),
            }],
            logging: LoggingConfig::default(),
        }
    }
}

impl FromStr for Config {
    type Err = ConfigError;

    /// Parse configuration from a TOML string
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let config: Config = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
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

        let config: Config = config_str.parse().unwrap();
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

        let result: Result<Config, _> = config_str.parse();
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_no_proxies() {
        let config_str = r#"
[logging]
level = "info"
"#;

        let result: Result<Config, _> = config_str.parse();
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

        let config: Config = config_str.parse().unwrap();
        assert_eq!(config.proxies.len(), 2);
    }

    #[test]
    fn test_allowed_proxies_empty() {
        let allowed = AllowedProxies::from_strings(&[]).unwrap();
        assert!(allowed.is_empty());
        assert!(allowed.is_allowed(&"192.168.1.1".parse().unwrap()));
        assert!(allowed.is_allowed(&"2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn test_allowed_proxies_ipv4_cidr() {
        let cidrs = vec![
            "10.0.0.0/8".to_string(),
            "192.168.1.0/24".to_string(),
        ];
        let allowed = AllowedProxies::from_strings(&cidrs).unwrap();

        assert!(allowed.is_allowed(&"10.0.0.1".parse().unwrap()));
        assert!(allowed.is_allowed(&"10.255.255.255".parse().unwrap()));
        assert!(allowed.is_allowed(&"192.168.1.100".parse().unwrap()));

        assert!(!allowed.is_allowed(&"192.168.2.1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"172.16.0.1".parse().unwrap()));
    }

    #[test]
    fn test_allowed_proxies_ipv6_cidr() {
        let cidrs = vec![
            "2001:db8::/32".to_string(),
            "fe80::/10".to_string(),
        ];
        let allowed = AllowedProxies::from_strings(&cidrs).unwrap();

        assert!(allowed.is_allowed(&"2001:db8::1".parse().unwrap()));
        assert!(allowed.is_allowed(&"2001:db8:abcd::1234".parse().unwrap()));
        assert!(allowed.is_allowed(&"fe80::1".parse().unwrap()));

        assert!(!allowed.is_allowed(&"2001:db9::1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"::1".parse().unwrap()));
    }

    #[test]
    fn test_allowed_proxies_mixed_ipv4_ipv6() {
        let cidrs = vec![
            "10.0.0.0/8".to_string(),
            "2001:db8::/32".to_string(),
        ];
        let allowed = AllowedProxies::from_strings(&cidrs).unwrap();

        assert!(allowed.is_allowed(&"10.0.0.1".parse().unwrap()));
        assert!(allowed.is_allowed(&"2001:db8::1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"192.168.1.1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"2001:db9::1".parse().unwrap()));
    }

    #[test]
    fn test_allowed_proxies_single_ip() {
        let cidrs = vec![
            "10.0.0.1/32".to_string(),
            "2001:db8::1/128".to_string(),
        ];
        let allowed = AllowedProxies::from_strings(&cidrs).unwrap();

        assert!(allowed.is_allowed(&"10.0.0.1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"10.0.0.2".parse().unwrap()));
        assert!(allowed.is_allowed(&"2001:db8::1".parse().unwrap()));
        assert!(!allowed.is_allowed(&"2001:db8::2".parse().unwrap()));
    }

    #[test]
    fn test_allowed_proxies_invalid_cidr() {
        let cidrs = vec!["invalid".to_string()];
        let result = AllowedProxies::from_strings(&cidrs);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_with_allowed_proxies() {
        let config_str = r#"
[[proxies]]
listen_addr = "0.0.0.0:5000"
upstream_addr = "127.0.0.1:25565"
allowed_proxies = ["10.0.0.0/8", "192.168.0.0/16", "2001:db8::/32"]

[logging]
level = "debug"
"#;

        let config: Config = config_str.parse().unwrap();
        assert_eq!(config.proxies[0].allowed_proxies.len(), 3);
        assert_eq!(config.proxies[0].allowed_proxies[0], "10.0.0.0/8");
    }

    #[test]
    fn test_config_with_invalid_cidr() {
        let config_str = r#"
[[proxies]]
listen_addr = "0.0.0.0:5000"
upstream_addr = "127.0.0.1:25565"
allowed_proxies = ["invalid-cidr"]
"#;

        let result: Result<Config, _> = config_str.parse();
        assert!(result.is_err());
    }
}