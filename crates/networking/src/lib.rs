//! Accepting clients and exchanging packets with them over TCP.

mod address_limit;
mod client;
mod connection;
mod login;
mod session;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};
use tracing::{debug, warn};
use uuid::Uuid;
use waterlemon_auth::{ServerKey, SessionService};
use waterlemon_protocol::EncodeError;
use waterlemon_protocol::status::{Clientbound, ServerStatus};

use crate::address_limit::AddressLimit;
use crate::client::serve_client;
use crate::connection::ConnectionError;

/// Clients served at the same time. Further ones wait in the system's queue.
const MAX_CONNECTIONS: usize = 256;

/// Clients served at the same time from one address. Players in one household
/// share an address, but no single one can use up all connections.
const MAX_CONNECTIONS_PER_ADDRESS: usize = 16;

/// Time for the whole connection, so that a client sending single bytes cannot
/// hold it forever. Vanilla allows 30 seconds of silence between reads.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// A pause after a failed accept, e.g. when the system runs out of sockets.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Why the server cannot start listening.
#[derive(Debug, thiserror::Error)]
pub enum BindError {
    #[error("cannot resolve the address {address}")]
    Resolve { address: String, source: io::Error },
    #[error("cannot listen on {address}")]
    Listen {
        address: SocketAddr,
        source: io::Error,
    },
    #[error("the server status cannot be sent to clients")]
    Status(#[from] EncodeError),
    #[error("the system does not provide random numbers")]
    Random(#[from] getrandom::Error),
}

/// How players prove who they are.
pub enum Authentication {
    /// Mojang confirms the account and the connection is encrypted.
    Online {
        key: Arc<ServerKey>,
        sessions: Arc<SessionService>,
    },
    /// Anyone can use any name.
    Offline,
}

/// What every connection needs.
struct Shared {
    /// An encoded packet.
    status_response: Vec<u8>,
    authentication: Authentication,
    /// Sent to every player, new after every start.
    session_id: Uuid,
}

/// A server bound to its address.
pub struct Server {
    listener: TcpListener,
    local_address: SocketAddr,
    shared: Arc<Shared>,
}

impl Server {
    /// Starts listening on `address`, a host name or IP address with a port.
    pub async fn bind(
        address: &str,
        status: &ServerStatus,
        authentication: Authentication,
    ) -> Result<Self, BindError> {
        let status_response = Clientbound::StatusResponse(status).encode()?;
        let mut session_id = [0; 16];
        getrandom::fill(&mut session_id)?;
        let address = resolve(address)
            .await
            .map_err(|source| BindError::Resolve {
                address: address.to_owned(),
                source,
            })?;
        let failed = |source| BindError::Listen { address, source };
        let listener = TcpListener::bind(address).await.map_err(failed)?;
        Ok(Self {
            local_address: listener.local_addr().map_err(failed)?,
            listener,
            shared: Arc::new(Shared {
                status_response,
                authentication,
                session_id: uuid::Builder::from_random_bytes(session_id).into_uuid(),
            }),
        })
    }

    /// The address in use, with the real port if port 0 was requested.
    pub fn local_address(&self) -> SocketAddr {
        self.local_address
    }

    /// Serves clients until the returned future is dropped.
    pub async fn run(self) {
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let addresses = AddressLimit::new(MAX_CONNECTIONS_PER_ADDRESS);
        // The semaphore is never closed, so there is always a next slot.
        while let Ok(slot) = Arc::clone(&slots).acquire_owned().await {
            match self.listener.accept().await {
                Ok((stream, peer)) => {
                    let Some(place) = addresses.take(peer.ip()) else {
                        debug!(%peer, "too many connections from this address");
                        continue;
                    };
                    let shared = Arc::clone(&self.shared);
                    tokio::spawn(async move {
                        // Failures are caused by the client, so by default they
                        // must not be able to flood the log.
                        match handle(stream, peer, &shared).await {
                            Ok(()) => debug!(%peer, "connection closed"),
                            Err(error) => debug!(%peer, %error, "connection closed"),
                        }
                        drop((place, slot));
                    });
                }
                Err(error) => {
                    warn!(%error, "cannot accept a connection");
                    sleep(ACCEPT_RETRY_DELAY).await;
                }
            }
        }
    }
}

/// Prefers IPv4 like Java does. The Minecraft client would not find a server
/// listening only on the IPv6 address of `localhost`.
async fn resolve(address: &str) -> io::Result<SocketAddr> {
    let candidates: Vec<_> = lookup_host(address).await?.collect();
    candidates
        .iter()
        .find(|candidate| candidate.is_ipv4())
        .or(candidates.first())
        .copied()
        .ok_or_else(|| io::ErrorKind::AddrNotAvailable.into())
}

async fn handle(
    stream: TcpStream,
    peer: SocketAddr,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    stream.set_nodelay(true)?;
    timeout(TIME_LIMIT, serve_client(stream, peer, shared))
        .await
        .map_err(|_| ConnectionError::TimedOut)?
}
