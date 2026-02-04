//! UDP Proxy implementation with Simple Proxy Protocol support
//!
//! This module provides the core UDP proxy functionality that:
//! 1. Listens for incoming UDP packets
//! 2. Checks if packets already have an SPP header
//! 3. Adds SPP header if not present
//! 4. Forwards packets to the upstream server
//! 5. Returns responses to the original client

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::RwLock;
use tracing::{debug, error, info, trace};

use crate::config::{AllowedProxies, ProxyConfig};
use crate::spp::{SppHeader, SPP_HEADER_SIZE};

/// Maximum UDP packet size (including headers)
const MAX_PACKET_SIZE: usize = 65535;

/// Default session timeout for client mappings
const DEFAULT_SESSION_TIMEOUT: Duration = Duration::from_secs(60);

/// Represents an active client session
#[derive(Debug)]
struct ClientSession {
    /// The socket used to communicate with upstream for this client
    upstream_socket: Arc<UdpSocket>,
    /// Last activity timestamp
    last_activity: Instant,
}

/// UDP Proxy with Simple Proxy Protocol support
pub struct UdpProxy {
    /// Configuration
    config: ProxyConfig,
    /// Listen socket for incoming connections
    listen_socket: UdpSocket,
    /// Upstream address to forward packets to
    upstream_addr: SocketAddr,
    /// Client sessions mapped by their address
    sessions: Arc<RwLock<HashMap<SocketAddr, ClientSession>>>,
    /// Session timeout duration
    session_timeout: Duration,
    /// Allowed proxy IP ranges
    allowed_proxies: AllowedProxies,
}

impl UdpProxy {
    /// Create a new UDP proxy instance
    pub async fn new(config: ProxyConfig) -> anyhow::Result<Self> {
        let listen_addr: SocketAddr = config.listen_addr.parse()?;
        let upstream_addr: SocketAddr = config.upstream_addr.parse()?;

        info!(
            "Creating UDP proxy: {} -> {}",
            listen_addr, upstream_addr
        );

        let listen_socket = UdpSocket::bind(listen_addr).await?;

        let session_timeout = config
            .session_timeout_secs
            .map(Duration::from_secs)
            .unwrap_or(DEFAULT_SESSION_TIMEOUT);

        let allowed_proxies = AllowedProxies::from_strings(&config.allowed_proxies)?;

        if !allowed_proxies.is_empty() {
            info!(
                "Allowed proxy ranges configured: {:?}",
                config.allowed_proxies
            );
        }

        Ok(Self {
            config,
            listen_socket,
            upstream_addr,
            sessions: Arc::new(RwLock::new(HashMap::new())),
            session_timeout,
            allowed_proxies,
        })
    }

    /// Run the proxy server
    pub async fn run(self: Arc<Self>) -> anyhow::Result<()> {
        info!(
            "Starting UDP proxy on {} -> {}",
            self.config.listen_addr, self.config.upstream_addr
        );

        let cleanup_self = Arc::clone(&self);
        tokio::spawn(async move {
            cleanup_self.session_cleanup_task().await;
        });

        let mut buf = [0u8; MAX_PACKET_SIZE];

        loop {
            match self.listen_socket.recv_from(&mut buf).await {
                Ok((len, client_addr)) => {
                    let data = buf[..len].to_vec();
                    let proxy_self = Arc::clone(&self);

                    tokio::spawn(async move {
                        if let Err(e) = proxy_self.handle_client_packet(client_addr, data).await {
                            error!("Error handling packet from {}: {}", client_addr, e);
                        }
                    });
                }
                Err(e) => {
                    error!("Error receiving packet: {}", e);
                }
            }
        }
    }

    /// Handle an incoming packet from a client
    async fn handle_client_packet(
        &self,
        client_addr: SocketAddr,
        data: Vec<u8>,
    ) -> anyhow::Result<()> {
        trace!(
            "Received {} bytes from client {}",
            data.len(),
            client_addr
        );

        let packet_to_send = if SppHeader::is_spp_packet(&data) {
            if !self.allowed_proxies.is_allowed(&client_addr.ip()) {
                debug!(
                    "Dropping packet from {} - SPP header present but sender IP not in allowed proxies list",
                    client_addr
                );
                return Ok(());
            }

            debug!(
                "Packet from {} already has SPP header, forwarding unchanged",
                client_addr
            );
            data
        } else {
            let listen_addr: SocketAddr = self.config.listen_addr.parse()?;
            let header = SppHeader::new(client_addr, listen_addr);

            debug!(
                "Adding SPP header for client {} (proxy: {})",
                client_addr, listen_addr
            );

            header.prepend_to(&data)
        };

        let upstream_socket = self.get_or_create_session(client_addr).await?;

        upstream_socket
            .send_to(&packet_to_send, self.upstream_addr)
            .await?;

        trace!(
            "Forwarded {} bytes to upstream {}",
            packet_to_send.len(),
            self.upstream_addr
        );

        Ok(())
    }

    /// Get or create a session for a client
    async fn get_or_create_session(
        &self,
        client_addr: SocketAddr,
    ) -> anyhow::Result<Arc<UdpSocket>> {
        {
            let mut sessions = self.sessions.write().await;
            if let Some(session) = sessions.get_mut(&client_addr) {
                session.last_activity = Instant::now();
                return Ok(Arc::clone(&session.upstream_socket));
            }
        }

        debug!("Creating new session for client {}", client_addr);

        let upstream_socket = UdpSocket::bind("0.0.0.0:0").await?;
        let upstream_socket = Arc::new(upstream_socket);
        let response_socket = Arc::clone(&upstream_socket);
        let client_addr_clone = client_addr;
        let proxy_self_sessions = Arc::clone(&self.sessions);

        tokio::spawn(async move {
            let mut buf = [0u8; MAX_PACKET_SIZE];

            loop {
                match response_socket.recv_from(&mut buf).await {
                    Ok((len, _upstream_addr)) => {
                        let response_data = &buf[..len];

                        trace!(
                            "Received {} bytes response for client {}",
                            len,
                            client_addr_clone
                        );

                        let payload = if SppHeader::is_spp_packet(response_data) {
                            debug!("Stripping SPP header from response to {}", client_addr_clone);
                            &response_data[SPP_HEADER_SIZE..]
                        } else {
                            response_data
                        };

                        match UdpSocket::bind("0.0.0.0:0").await {
                            Ok(reply_socket) => {
                                if let Err(e) = reply_socket.send_to(payload, client_addr_clone).await {
                                    error!(
                                        "Failed to send response to client {}: {}",
                                        client_addr_clone, e
                                    );
                                }
                            }
                            Err(e) => {
                                error!("Failed to create reply socket: {}", e);
                            }
                        }

                        if let Some(session) = proxy_self_sessions.write().await.get_mut(&client_addr_clone) {
                            session.last_activity = Instant::now();
                        }
                    }
                    Err(e) => {
                        debug!(
                            "Response handler for {} exiting: {}",
                            client_addr_clone, e
                        );
                        break;
                    }
                }
            }
        });

        let session = ClientSession {
            upstream_socket: Arc::clone(&upstream_socket),
            last_activity: Instant::now(),
        };

        self.sessions.write().await.insert(client_addr, session);

        Ok(upstream_socket)
    }

    /// Periodically clean up expired sessions
    async fn session_cleanup_task(&self) {
        let cleanup_interval = self.session_timeout / 2;

        loop {
            tokio::time::sleep(cleanup_interval).await;

            let now = Instant::now();
            let mut sessions = self.sessions.write().await;

            let expired: Vec<SocketAddr> = sessions
                .iter()
                .filter(|(_, session)| now.duration_since(session.last_activity) > self.session_timeout)
                .map(|(addr, _)| *addr)
                .collect();

            for addr in expired {
                debug!("Removing expired session for {}", addr);
                sessions.remove(&addr);
            }

            if !sessions.is_empty() {
                trace!("Active sessions: {}", sessions.len());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_proxy_creation() {
        let config = ProxyConfig {
            listen_addr: "127.0.0.1:0".to_string(),
            upstream_addr: "127.0.0.1:9999".to_string(),
            session_timeout_secs: Some(30),
            allowed_proxies: Vec::new(),
        };

        let proxy = UdpProxy::new(config).await;
        assert!(proxy.is_ok());
    }

    #[tokio::test]
    async fn test_proxy_creation_with_allowed_proxies() {
        let config = ProxyConfig {
            listen_addr: "127.0.0.1:0".to_string(),
            upstream_addr: "127.0.0.1:9999".to_string(),
            session_timeout_secs: Some(30),
            allowed_proxies: vec![
                "10.0.0.0/8".to_string(),
                "2001:db8::/32".to_string(),
            ],
        };

        let proxy = UdpProxy::new(config).await;
        assert!(proxy.is_ok());
    }
}