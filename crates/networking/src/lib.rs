//! Accepting clients and exchanging packets with them over TCP.

mod address_limit;
mod client;
mod configuration;
mod connection;
mod login;
mod movement;
mod players;
mod session;
mod view;

use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};
use tracing::{debug, warn};
use uuid::Uuid;
use waterlemon_auth::{ServerKey, SessionService};
use waterlemon_protocol::EncodeError;
use waterlemon_protocol::chunk::{ChunkData, Section};
use waterlemon_protocol::status::{Clientbound, ServerStatus};
use waterlemon_world::{BlockState, Chunk, World};

use crate::address_limit::AddressLimit;
use crate::client::serve_client;
use crate::configuration::Configuration;
use crate::connection::ConnectionError;
use crate::players::Players;

/// Clients served at the same time in addition to the maximum number of players,
/// e.g. those that only ask for the status. Further ones wait in the system's
/// queue.
const MAX_OTHER_CONNECTIONS: usize = 256;

/// Clients served at the same time from one address. Players in one household
/// share an address, but no single one can use up all connections.
const MAX_CONNECTIONS_PER_ADDRESS: usize = 16;

/// Time for all players to leave when the server stops.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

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
    #[error("the server data cannot be sent to clients")]
    Encode(#[from] EncodeError),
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

/// What the server offers to its clients.
pub struct Settings {
    /// Also sets the maximum number of players. The number of online players is
    /// ignored.
    pub status: ServerStatus,
    pub authentication: Authentication,
    pub world: World,
    /// How far players see, in chunks.
    pub view_distance: u8,
}

/// What every connection needs.
struct Shared {
    settings: Settings,
    /// Sent to every player, new after every start.
    session_id: Uuid,
    configuration: Configuration,
    /// The encoded chunk of the world, the same at every position.
    chunk: ChunkData,
    players: Arc<Players>,
}

impl Shared {
    fn new(settings: Settings) -> Result<Self, BindError> {
        let mut session_id = [0; 16];
        getrandom::fill(&mut session_id)?;
        let shared = Self {
            session_id: uuid::Builder::from_random_bytes(session_id).into_uuid(),
            configuration: Configuration::new()?,
            chunk: encode_chunk(settings.world.chunk())?,
            players: Players::new(settings.status.players.max),
            settings,
        };
        // Reports a status that is too long before the first client asks.
        shared.status_response()?;
        Ok(shared)
    }

    fn status_response(&self) -> Result<Vec<u8>, EncodeError> {
        let mut status = self.settings.status.clone();
        status.players.online = self.players.online();
        Clientbound::StatusResponse(&status).encode()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
impl Shared {
    fn for_tests() -> Self {
        use waterlemon_protocol::status::{Players, Version};

        let status = ServerStatus {
            version: Version {
                name: String::new(),
                protocol: 0,
            },
            players: Players { max: 20, online: 0 },
            description: String::new(),
        };
        Self::new(Settings {
            status,
            authentication: Authentication::Offline,
            world: World::flat(),
            view_distance: 2,
        })
        .expect("valid data")
    }
}

fn encode_chunk(chunk: &Chunk) -> Result<ChunkData, EncodeError> {
    let blocks: Vec<_> = chunk
        .sections()
        .iter()
        .map(|section| section.each_ref().map(|block| block.id()))
        .collect();
    let sections: Vec<_> = blocks
        .iter()
        .map(|blocks| {
            let non_air = blocks
                .iter()
                .filter(|block| **block != BlockState::AIR.id());
            Section {
                blocks,
                non_air: u16::try_from(non_air.count()).unwrap_or(u16::MAX),
                biome: World::BIOME,
            }
        })
        .collect();
    ChunkData::encode(&sections, &chunk.heights(), &chunk.sky_light())
}

/// A server bound to its address.
pub struct Server {
    listener: TcpListener,
    local_address: SocketAddr,
    shared: Arc<Shared>,
}

impl Server {
    /// Starts listening on `address`, a host name or IP address with a port.
    pub async fn bind(address: &str, settings: Settings) -> Result<Self, BindError> {
        let shared = Shared::new(settings)?;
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
            shared: Arc::new(shared),
        })
    }

    /// The address in use, with the real port if port 0 was requested.
    pub fn local_address(&self) -> SocketAddr {
        self.local_address
    }

    /// Serves clients until `stop` completes. Then disconnects all players and
    /// returns the result of `stop`.
    pub async fn run<T>(self, stop: impl Future<Output = T>) -> T {
        let players = &self.shared.players;
        let slots = MAX_OTHER_CONNECTIONS + usize::from(players.max());
        let slots = Arc::new(Semaphore::new(slots));
        let addresses = AddressLimit::new(MAX_CONNECTIONS_PER_ADDRESS);
        let mut stop = pin!(stop);

        let result = loop {
            let next = async {
                let slot = Arc::clone(&slots).acquire_owned().await;
                (slot, self.listener.accept().await)
            };
            let (slot, accepted) = tokio::select! {
                result = &mut stop => break result,
                next = next => next,
            };
            match accepted {
                Ok((stream, peer)) => {
                    let Some(place) = addresses.take(peer.ip()) else {
                        debug!(%peer, "too many connections from this address");
                        continue;
                    };
                    let shared = Arc::clone(&self.shared);
                    tokio::spawn(async move {
                        // Failures are caused by the client, so by default they
                        // must not be able to flood the log.
                        match handle(stream, &shared).await {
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
        };

        // Nobody new can connect while the players leave.
        drop(self.listener);
        if timeout(SHUTDOWN_LIMIT, players.shut_down()).await.is_err() {
            warn!("some players did not disconnect in time");
        }
        result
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

async fn handle(stream: TcpStream, shared: &Shared) -> Result<(), ConnectionError> {
    stream.set_nodelay(true)?;
    serve_client(stream, shared).await
}
