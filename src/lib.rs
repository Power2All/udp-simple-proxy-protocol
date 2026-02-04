//! UDP Simple Proxy Protocol UDP Plugin
//!
//! This library implements Cloudflare's Simple Proxy Protocol (SPP) for UDP traffic.
//! It can be used as a standalone UDP proxy.
//!
//! # Simple Proxy Protocol
//!
//! The Simple Proxy Protocol is a lightweight protocol designed by Cloudflare for
//! preserving client IP information when proxying UDP traffic. It uses a fixed
//! 38-byte header prepended to each UDP datagram.
//!
//! ## Header Format
//!
//! | Field | Size | Description |
//! |-------|------|-------------|
//! | Magic | 2 bytes | `0x56EC` |
//! | Client Address | 16 bytes | IPv6 or IPv4-mapped IPv6 |
//! | Proxy Address | 16 bytes | IPv6 or IPv4-mapped IPv6 |
//! | Client Port | 2 bytes | Big-endian |
//! | Proxy Port | 2 bytes | Big-endian |
//!
//! # Usage
//!
//! ```rust,no_run
//! use udp_simple_proxy_protocol::spp::SppHeader;
//! use std::net::SocketAddr;
//!
//! // Create an SPP header
//! let client: SocketAddr = "192.168.1.100:12345".parse().unwrap();
//! let proxy: SocketAddr = "10.0.0.1:8080".parse().unwrap();
//! let header = SppHeader::new(client, proxy);
//!
//! // Serialize to bytes
//! let bytes = header.to_bytes();
//!
//! // Prepend to payload
//! let payload = b"Hello, World!";
//! let packet = header.prepend_to(payload);
//!
//! // Check if a packet has SPP header
//! assert!(SppHeader::is_spp_packet(&packet));
//!
//! // Parse the header
//! let (parsed_header, parsed_payload) = SppHeader::parse(&packet).unwrap();
//! assert_eq!(parsed_payload, payload);
//! ```

pub mod config;
pub mod proxy;
pub mod spp;

pub use config::{AllowedProxies, Config, ProxyConfig};
pub use proxy::UdpProxy;
pub use spp::{SppHeader, SPP_HEADER_SIZE, SPP_MAGIC};