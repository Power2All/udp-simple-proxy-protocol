//! Simple Proxy Protocol (SPP) implementation
//!
//! Implements Cloudflare's Simple Proxy Protocol header format.
//! See: https://developers.cloudflare.com/spectrum/reference/simple-proxy-protocol-header/
//!
//! Header Structure (38 bytes total):
//! - Magic Number: 2 bytes (0x56EC)
//! - Client Address: 16 bytes (IPv6 or IPv4-mapped IPv6)
//! - Proxy Address: 16 bytes (IPv6 or IPv4-mapped IPv6)
//! - Client Port: 2 bytes (network byte order)
//! - Proxy Port: 2 bytes (network byte order)

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use thiserror::Error;

/// SPP Magic number identifying the protocol
pub const SPP_MAGIC: u16 = 0x56EC;

/// Total size of the SPP header in bytes
pub const SPP_HEADER_SIZE: usize = 38;

/// Errors that can occur during SPP operations
#[derive(Error, Debug)]
pub enum SppError {
    #[error("Buffer too small: expected at least {expected} bytes, got {actual}")]
    BufferTooSmall { expected: usize, actual: usize },

    #[error("Invalid magic number: expected 0x{:04X}, got 0x{actual:04X}", SPP_MAGIC)]
    InvalidMagic { actual: u16 },

    #[error("Failed to parse IP address")]
    InvalidAddress,
}

/// Represents a Simple Proxy Protocol header
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SppHeader {
    /// Client's original IP address
    pub client_addr: IpAddr,
    /// Proxy's IP address (the address the client connected to)
    pub proxy_addr: IpAddr,
    /// Client's original source port
    pub client_port: u16,
    /// Proxy's destination port
    pub proxy_port: u16,
}

impl SppHeader {
    /// Create a new SPP header from socket addresses
    pub fn new(client: SocketAddr, proxy: SocketAddr) -> Self {
        Self {
            client_addr: client.ip(),
            proxy_addr: proxy.ip(),
            client_port: client.port(),
            proxy_port: proxy.port(),
        }
    }

    /// Check if a buffer starts with an SPP header
    ///
    /// Returns true if the buffer is large enough and starts with the SPP magic number
    pub fn is_spp_packet(data: &[u8]) -> bool {
        if data.len() < SPP_HEADER_SIZE {
            return false;
        }

        let magic = u16::from_be_bytes([data[0], data[1]]);
        magic == SPP_MAGIC
    }

    /// Parse an SPP header from a byte buffer
    ///
    /// Returns the parsed header and the remaining payload
    pub fn parse(data: &[u8]) -> Result<(Self, &[u8]), SppError> {
        if data.len() < SPP_HEADER_SIZE {
            return Err(SppError::BufferTooSmall {
                expected: SPP_HEADER_SIZE,
                actual: data.len(),
            });
        }

        let magic = u16::from_be_bytes([data[0], data[1]]);
        if magic != SPP_MAGIC {
            return Err(SppError::InvalidMagic { actual: magic });
        }

        let client_addr_bytes: [u8; 16] = data[2..18].try_into().unwrap();
        let client_addr = bytes_to_ip(client_addr_bytes);

        let proxy_addr_bytes: [u8; 16] = data[18..34].try_into().unwrap();
        let proxy_addr = bytes_to_ip(proxy_addr_bytes);

        let client_port = u16::from_be_bytes([data[34], data[35]]);

        let proxy_port = u16::from_be_bytes([data[36], data[37]]);

        let header = Self {
            client_addr,
            proxy_addr,
            client_port,
            proxy_port,
        };

        let payload = &data[SPP_HEADER_SIZE..];
        Ok((header, payload))
    }

    /// Serialize the SPP header to bytes
    ///
    /// Returns a fixed-size array containing the serialized header
    pub fn to_bytes(&self) -> [u8; SPP_HEADER_SIZE] {
        let mut buf = [0u8; SPP_HEADER_SIZE];

        buf[0..2].copy_from_slice(&SPP_MAGIC.to_be_bytes());
        buf[2..18].copy_from_slice(&ip_to_bytes(self.client_addr));
        buf[18..34].copy_from_slice(&ip_to_bytes(self.proxy_addr));
        buf[34..36].copy_from_slice(&self.client_port.to_be_bytes());
        buf[36..38].copy_from_slice(&self.proxy_port.to_be_bytes());
        buf
    }

    /// Prepend the SPP header to a payload
    ///
    /// Returns a new Vec containing the header followed by the payload
    pub fn prepend_to(&self, payload: &[u8]) -> Vec<u8> {
        let mut result = Vec::with_capacity(SPP_HEADER_SIZE + payload.len());
        result.extend_from_slice(&self.to_bytes());
        result.extend_from_slice(payload);
        result
    }

    /// Get the client socket address
    pub fn client_socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.client_addr, self.client_port)
    }

    /// Get the proxy socket address
    pub fn proxy_socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.proxy_addr, self.proxy_port)
    }
}

/// Convert an IP address to 16 bytes (IPv6 format)
///
/// IPv4 addresses are converted to IPv4-mapped IPv6 addresses (::ffff:x.x.x.x)
fn ip_to_bytes(ip: IpAddr) -> [u8; 16] {
    match ip {
        IpAddr::V4(v4) => v4.to_ipv6_mapped().octets(),
        IpAddr::V6(v6) => v6.octets(),
    }
}

/// Convert 16 bytes to an IP address
///
/// If the bytes represent an IPv4-mapped IPv6 address, returns the IPv4 address
fn bytes_to_ip(bytes: [u8; 16]) -> IpAddr {
    let v6 = Ipv6Addr::from(bytes);

    if let Some(v4) = v6.to_ipv4_mapped() {
        IpAddr::V4(v4)
    } else {
        IpAddr::V6(v6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spp_header_roundtrip_ipv4() {
        let header = SppHeader::new(
            "192.168.1.100:12345".parse().unwrap(),
            "10.0.0.1:8080".parse().unwrap(),
        );

        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), SPP_HEADER_SIZE);

        let (parsed, payload) = SppHeader::parse(&bytes).unwrap();
        assert_eq!(parsed, header);
        assert!(payload.is_empty());
    }

    #[test]
    fn test_spp_header_roundtrip_ipv6() {
        let header = SppHeader::new(
            "[2001:db8::1]:12345".parse().unwrap(),
            "[2001:db8::2]:8080".parse().unwrap(),
        );

        let bytes = header.to_bytes();
        let (parsed, _) = SppHeader::parse(&bytes).unwrap();
        assert_eq!(parsed, header);
    }

    #[test]
    fn test_is_spp_packet() {
        let header = SppHeader::new(
            "192.168.1.1:1234".parse().unwrap(),
            "10.0.0.1:5678".parse().unwrap(),
        );

        let bytes = header.to_bytes();
        assert!(SppHeader::is_spp_packet(&bytes));

        let mut with_payload = bytes.to_vec();
        with_payload.extend_from_slice(b"hello world");
        assert!(SppHeader::is_spp_packet(&with_payload));

        let mut invalid = bytes;
        invalid[0] = 0x00;
        invalid[1] = 0x00;
        assert!(!SppHeader::is_spp_packet(&invalid));

        assert!(!SppHeader::is_spp_packet(&[0x56, 0xEC]));
    }

    #[test]
    fn test_prepend_to_payload() {
        let header = SppHeader::new(
            "192.168.1.1:1234".parse().unwrap(),
            "10.0.0.1:5678".parse().unwrap(),
        );

        let payload = b"test payload";
        let result = header.prepend_to(payload);

        assert_eq!(result.len(), SPP_HEADER_SIZE + payload.len());

        let (parsed, parsed_payload) = SppHeader::parse(&result).unwrap();
        assert_eq!(parsed, header);
        assert_eq!(parsed_payload, payload);
    }

    #[test]
    fn test_invalid_magic() {
        let mut bytes = [0u8; SPP_HEADER_SIZE];
        bytes[0] = 0x12;
        bytes[1] = 0x34;

        let result = SppHeader::parse(&bytes);
        assert!(matches!(result, Err(SppError::InvalidMagic { actual: 0x1234 })));
    }

    #[test]
    fn test_buffer_too_small() {
        let bytes = [0u8; 10];
        let result = SppHeader::parse(&bytes);
        assert!(matches!(
            result,
            Err(SppError::BufferTooSmall {
                expected: SPP_HEADER_SIZE,
                actual: 10
            })
        ));
    }
}