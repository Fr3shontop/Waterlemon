//! The Configuration state: preparing the client for the world.

use tokio::io::{AsyncRead, AsyncWrite};
use waterlemon_data::{TAGS, synchronized};
use waterlemon_protocol::EncodeError;
use waterlemon_protocol::configuration::{Clientbound, KnownPack, Serverbound};

use crate::connection::{Connection, ConnectionError};

/// Shown on the debug screen of the client.
const BRAND: &str = "Waterlemon";

/// The packets that every player gets, encoded once.
pub struct Configuration {
    offer: [Vec<u8>; 3],
    registries: Vec<Vec<u8>>,
}

impl Configuration {
    pub fn new() -> Result<Self, EncodeError> {
        let registries = synchronized::ALL
            .iter()
            .map(|registry| Clientbound::RegistryData(registry).encode())
            .chain([
                Clientbound::UpdateTags(&TAGS).encode(),
                Clientbound::Finish.encode(),
            ])
            .collect::<Result<_, _>>()?;
        Ok(Self {
            offer: [
                Clientbound::Brand(BRAND).encode()?,
                Clientbound::EnabledFeatures(&["minecraft:vanilla"]).encode()?,
                Clientbound::SelectKnownPacks(&[KnownPack::VANILLA]).encode()?,
            ],
            registries,
        })
    }

    /// Sends the registries in the same order as vanilla and waits until the
    /// client is ready to play.
    ///
    /// The registries contain only names, so the client must have the vanilla
    /// data of the same version.
    pub async fn send(
        &self,
        connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    ) -> Result<(), ConnectionError> {
        for packet in &self.offer {
            connection.send(packet).await?;
        }
        loop {
            let packet = receive(connection).await?;
            match Serverbound::decode(&packet)? {
                Serverbound::SelectKnownPacks(packs) if packs.contains(&KnownPack::VANILLA) => {
                    break;
                }
                Serverbound::SelectKnownPacks(_) => return Err(ConnectionError::NoVanillaPack),
                Serverbound::Finish => return Err(ConnectionError::UnexpectedPacket),
                Serverbound::Ignored => {}
            }
        }
        for packet in &self.registries {
            connection.send(packet).await?;
        }
        loop {
            let packet = receive(connection).await?;
            match Serverbound::decode(&packet)? {
                Serverbound::Finish => return Ok(()),
                Serverbound::SelectKnownPacks(_) => return Err(ConnectionError::UnexpectedPacket),
                Serverbound::Ignored => {}
            }
        }
    }
}

async fn receive(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
) -> Result<Vec<u8>, ConnectionError> {
    connection
        .receive()
        .await?
        .ok_or(ConnectionError::LoginAborted)
}
