//! Players who completed the login.

use tokio::io::{AsyncRead, AsyncWrite};
use waterlemon_common::GameProfile;
use waterlemon_protocol::configuration::Clientbound;

use crate::connection::{Connection, ConnectionError};

/// A logged in player with an open connection in the Configuration state.
///
/// Dropping it disconnects the player without an explanation.
pub struct PlayerSession<S> {
    profile: GameProfile,
    connection: Connection<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> PlayerSession<S> {
    /// `connection` must have just switched to the Configuration state.
    pub fn new(profile: GameProfile, connection: Connection<S>) -> Self {
        Self {
            profile,
            connection,
        }
    }

    pub fn profile(&self) -> &GameProfile {
        &self.profile
    }

    /// Ends the session and shows the reason to the player.
    pub async fn disconnect(mut self, reason: &str) -> Result<(), ConnectionError> {
        let packet = Clientbound::Disconnect { reason }.encode()?;
        self.connection.send(&packet).await?;
        self.connection.close().await
    }
}
