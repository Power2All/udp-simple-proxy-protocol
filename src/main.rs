//! UDP Simple Proxy Protocol UDP Proxy
//!
//! A standalone UDP proxy that implements Cloudflare's Simple Proxy Protocol.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use udp_simple_proxy_protocol::{Config, UdpProxy};

fn print_usage() {
    eprintln!(
        r#"
UDP Simple Proxy Protocol UDP Proxy

USAGE:
    udp-spp-proxy [OPTIONS]

OPTIONS:
    -c, --config <FILE>    Path to configuration file (TOML)
    -h, --help             Print this help message
    -V, --version          Print version information

ENVIRONMENT VARIABLES (when no config file is provided):
    SPP_LISTEN_ADDR        Listen address (e.g., 0.0.0.0:5000)
    SPP_UPSTREAM_ADDR      Upstream address (e.g., 127.0.0.1:25565)
    SPP_SESSION_TIMEOUT    Session timeout in seconds (default: 60)
    SPP_ALLOWED_PROXIES    Comma-separated CIDR ranges for allowed proxies
                           (e.g., 10.0.0.0/8,192.168.0.0/16,2001:db8::/32)
    SPP_LOG_LEVEL          Log level: trace, debug, info, warn, error (default: info)
    SPP_LOG_JSON           Set to any value to enable JSON logging

EXAMPLES:
    # Using a config file
    udp-spp-proxy -c config.toml

    # Using environment variables
    SPP_LISTEN_ADDR=0.0.0.0:5000 SPP_UPSTREAM_ADDR=127.0.0.1:25565 udp-spp-proxy
"#
    );
}

fn print_version() {
    println!(
        "udp-spp-proxy {} ({})",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_DESCRIPTION")
    );
}

fn parse_args() -> Result<Option<PathBuf>> {
    let args: Vec<String> = std::env::args().collect();
    let mut config_path: Option<PathBuf> = None;
    let mut i = 1;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            "-V" | "--version" => {
                print_version();
                std::process::exit(0);
            }
            "-c" | "--config" => {
                i += 1;
                if i >= args.len() {
                    anyhow::bail!("Missing argument for --config");
                }
                config_path = Some(PathBuf::from(&args[i]));
            }
            arg => {
                anyhow::bail!("Unknown argument: {}", arg);
            }
        }
        i += 1;
    }

    Ok(config_path)
}

fn setup_logging(config: &Config) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(&config.logging.level));

    let _ = config.logging.json;

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();
}

#[tokio::main]
async fn main() -> Result<()> {
    let config_path = match parse_args() {
        Ok(path) => path,
        Err(e) => {
            eprintln!("Error: {}", e);
            print_usage();
            std::process::exit(1);
        }
    };

    let config = if let Some(path) = config_path {
        Config::from_file(&path)?
    } else {
        match Config::from_env() {
            Ok(config) => config,
            Err(e) => {
                eprintln!("Error: {}", e);
                eprintln!("\nProvide a config file with -c or set environment variables.");
                print_usage();
                std::process::exit(1);
            }
        }
    };

    setup_logging(&config);

    info!(
        "Starting udp-spp-proxy v{}",
        env!("CARGO_PKG_VERSION")
    );

    let mut handles = Vec::new();

    for proxy_config in config.proxies {
        let proxy = Arc::new(UdpProxy::new(proxy_config).await?);

        let handle = tokio::spawn(async move {
            if let Err(e) = proxy.run().await {
                error!("Proxy error: {}", e);
            }
        });

        handles.push(handle);
    }

    for handle in handles {
        handle.await?;
    }

    Ok(())
}