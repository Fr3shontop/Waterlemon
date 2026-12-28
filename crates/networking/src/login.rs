//! The Login state, in the same order as in vanilla.
//!
//! Every step accepts exactly one kind of packet. Anything else ends the
//! connection.

use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::task::spawn_blocking;
use tracing::warn;
use waterlemon_auth::{ServerKey, SessionService, offline_profile};
use waterlemon_common::{GameProfile, TARGET_VERSION};
use waterlemon_protocol::handshake::{Intent, Intention};
use waterlemon_protocol::login::{Clientbound, Serverbound};
use waterlemon_protocol::text::Translation;

use crate::connection::{Connection, ConnectionError};
use crate::players::Place;
use crate::session::PlayerSession;
use crate::{Authentication, Shared};

/// Packets shorter than this are not worth compressing. The vanilla default.
const COMPRESSION_THRESHOLD: u16 = 256;

/// Clients with an older protocol only know the first translation key.
const FIRST_PROTOCOL_WITH_INCOMPATIBLE: i32 = 754;

/// Logs the client in or tells the player why that is not possible.
pub async fn log_in<S: AsyncRead + AsyncWrite + Unpin>(
    mut connection: Connection<S>,
    intention: &Intention<'_>,
    shared: &Shared,
) -> Result<PlayerSession<S>, ConnectionError> {
    match negotiate(&mut connection, intention, shared).await {
        Ok((profile, place)) => {
            connection.allow_player_packets();
            Ok(PlayerSession::new(profile, place, connection))
        }
        Err(error) => {
            if let Some(reason) = refusal(&error) {
                let packet = Clientbound::Disconnect(reason).encode()?;
                connection.send(&packet).await?;
                connection.close().await?;
            }
            Err(error)
        }
    }
}

async fn negotiate(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    intention: &Intention<'_>,
    shared: &Shared,
) -> Result<(GameProfile, Place), ConnectionError> {
    if intention.intent == Intent::Transfer {
        return Err(ConnectionError::Transferred);
    }
    if intention.protocol_version != TARGET_VERSION.protocol {
        return Err(ConnectionError::IncompatibleVersion(
            intention.protocol_version,
        ));
    }

    let packet = receive(connection).await?;
    let Serverbound::Hello { name, .. } = Serverbound::decode(&packet)? else {
        return Err(ConnectionError::UnexpectedPacket);
    };
    if !is_valid_name(name) {
        return Err(ConnectionError::InvalidName);
    }
    let profile = match &shared.settings.authentication {
        Authentication::Offline => offline_profile(name),
        Authentication::Online { key, sessions } => {
            authenticate(connection, name, key, sessions).await?
        }
    };

    let place = shared
        .players
        .join(profile.id)
        .ok_or(ConnectionError::ServerFull)?;

    let compression = Clientbound::Compression {
        threshold: COMPRESSION_THRESHOLD.into(),
    };
    connection.send(&compression.encode()?).await?;
    connection.enable_compression(COMPRESSION_THRESHOLD.into());
    let finished = Clientbound::LoginFinished {
        profile: &profile,
        session_id: shared.session_id,
    };
    connection.send(&finished.encode()?).await?;

    let packet = receive(connection).await?;
    if Serverbound::decode(&packet)? != Serverbound::LoginAcknowledged {
        return Err(ConnectionError::UnexpectedPacket);
    }
    Ok((profile, place))
}

/// Encrypts the connection and asks Mojang about the player.
async fn authenticate(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    name: &str,
    key: &Arc<ServerKey>,
    sessions: &Arc<SessionService>,
) -> Result<GameProfile, ConnectionError> {
    let mut challenge = [0; 4];
    getrandom::fill(&mut challenge)?;
    let request = Clientbound::Hello {
        public_key: key.public_key(),
        challenge: &challenge,
    };
    connection.send(&request.encode()?).await?;

    let packet = receive(connection).await?;
    let Serverbound::Key {
        secret,
        challenge: answer,
    } = Serverbound::decode(&packet)?
    else {
        return Err(ConnectionError::UnexpectedPacket);
    };
    let (secret, answer) = (secret.to_vec(), answer.to_vec());
    let task_key = Arc::clone(key);
    let secret =
        spawn_blocking(move || task_key.decrypt_answer(&secret, &answer, challenge)).await??;
    connection.enable_encryption(&secret);

    let server_hash = key.server_hash(&secret);
    let sessions = Arc::clone(sessions);
    let claimed_name = name.to_owned();
    spawn_blocking(move || sessions.verify(&claimed_name, &server_hash))
        .await?
        // Not caused by the client, so the administrator should know.
        .inspect_err(|error| warn!(%error, "cannot verify players"))?
        .ok_or_else(|| ConnectionError::NotVerified {
            name: name.to_owned(),
        })
}

async fn receive(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
) -> Result<Vec<u8>, ConnectionError> {
    connection
        .receive()
        .await?
        .ok_or(ConnectionError::LoginAborted)
}

/// Vanilla rules, except that it also accepts an empty name. The protocol
/// limits the length.
fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The explanation for the player. Clients that break the protocol get none.
fn refusal(error: &ConnectionError) -> Option<Translation<'static>> {
    let (key, arguments): (_, &[_]) = match error {
        ConnectionError::IncompatibleVersion(protocol) => (
            if *protocol < FIRST_PROTOCOL_WITH_INCOMPATIBLE {
                "multiplayer.disconnect.outdated_client"
            } else {
                "multiplayer.disconnect.incompatible"
            },
            &[TARGET_VERSION.name],
        ),
        ConnectionError::Transferred => ("multiplayer.disconnect.transfers_disabled", &[]),
        ConnectionError::ServerFull => ("multiplayer.disconnect.server_full", &[]),
        ConnectionError::NotVerified { .. } => ("multiplayer.disconnect.unverified_username", &[]),
        ConnectionError::Session(_) => ("multiplayer.disconnect.authservers_down", &[]),
        _ => return None,
    };
    Some(Translation { key, arguments })
}
