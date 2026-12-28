//! Who is on the server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use uuid::Uuid;

/// Translation keys of the messages for players who must leave.
const DUPLICATE_LOGIN: &str = "multiplayer.disconnect.duplicate_login";
pub const SERVER_SHUTDOWN: &str = "multiplayer.disconnect.server_shutdown";

/// The logged in players.
pub struct Players {
    max: u16,
    places: Arc<Semaphore>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Nobody may join, because the server stops.
    is_closed: bool,
    last_id: i32,
    sessions: HashMap<Uuid, Session>,
}

struct Session {
    id: i32,
    /// Tells the session to end and why.
    kick: oneshot::Sender<&'static str>,
}

impl Players {
    pub fn new(max: u16) -> Arc<Self> {
        Arc::new(Self {
            max,
            places: Arc::new(Semaphore::new(max.into())),
            state: Mutex::default(),
        })
    }

    pub fn max(&self) -> u16 {
        self.max
    }

    pub fn online(&self) -> u16 {
        // Never above the maximum.
        u16::try_from(self.state().sessions.len()).unwrap_or(self.max)
    }

    /// Adds a player, or returns `None` if the server is full or stops. An older
    /// session of the same player is told to end.
    pub fn join(self: &Arc<Self>, player: Uuid) -> Option<Place> {
        let permit = Arc::clone(&self.places).try_acquire_owned().ok()?;
        let (kick, kicked) = oneshot::channel();
        let mut state = self.state();
        if state.is_closed {
            return None;
        }
        state.last_id = state.last_id.wrapping_add(1);
        let id = state.last_id;
        if let Some(older) = state.sessions.insert(player, Session { id, kick }) {
            // It fails if that session is already ending.
            let _ = older.kick.send(DUPLICATE_LOGIN);
        }
        drop(state);
        Some(Place {
            id,
            kicked,
            player,
            players: Arc::clone(self),
            _permit: permit,
        })
    }

    /// Tells everyone to leave and waits until all sessions ended. Nobody can
    /// join from now on.
    pub async fn shut_down(&self) {
        let sessions = {
            let mut state = self.state();
            state.is_closed = true;
            std::mem::take(&mut state.sessions)
        };
        for session in sessions.into_values() {
            // It fails if the session is already ending.
            let _ = session.kick.send(SERVER_SHUTDOWN);
        }
        // Only an error if somebody closed the semaphore, which nobody does.
        let _ = self.places.acquire_many(self.max.into()).await;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change is a single step, so a panic cannot leave it half done.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The place of one session. Dropping it makes room for another player.
pub struct Place {
    /// Unique among the players, used as the ID of the player's entity.
    pub id: i32,
    /// Receives a translation key when the session must end.
    pub kicked: oneshot::Receiver<&'static str>,
    player: Uuid,
    players: Arc<Players>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = self.players.state();
        // The entry may already belong to a newer session of the player.
        if state.sessions.get(&self.player).map(|session| session.id) == Some(self.id) {
            state.sessions.remove(&self.player);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const ALEX: Uuid = Uuid::from_u128(1);
    const STEVE: Uuid = Uuid::from_u128(2);

    #[test]
    fn places_are_limited_and_reused() {
        let players = Players::new(1);
        let place = players.join(ALEX).expect("a free place");
        assert!(players.join(STEVE).is_none());
        assert_eq!(players.online(), 1);

        drop(place);
        assert_eq!(players.online(), 0);
        assert!(players.join(STEVE).is_some());
    }

    #[test]
    fn a_new_session_replaces_the_older_one() {
        let players = Players::new(3);
        let mut older = players.join(ALEX).expect("a free place");
        let mut other = players.join(STEVE).expect("a free place");
        let mut newer = players.join(ALEX).expect("a free place");

        assert_eq!(older.kicked.try_recv(), Ok(DUPLICATE_LOGIN));
        assert!(newer.kicked.try_recv().is_err());
        assert!(other.kicked.try_recv().is_err());
        assert_ne!(older.id, newer.id);

        // The end of the older session must not remove the newer one.
        drop(older);
        assert_eq!(players.online(), 2);
        drop(newer);
        assert_eq!(players.online(), 1);
    }

    #[tokio::test]
    async fn shutting_down_waits_for_everyone_and_lets_nobody_in() {
        let players = Players::new(2);
        let mut place = players.join(ALEX).expect("a free place");
        let task = tokio::spawn({
            let players = Arc::clone(&players);
            async move { players.shut_down().await }
        });

        assert_eq!((&mut place.kicked).await, Ok(SERVER_SHUTDOWN));
        assert!(players.join(STEVE).is_none());
        assert!(!task.is_finished());

        drop(place);
        task.await.expect("everyone left");
        assert!(players.join(STEVE).is_none());
    }
}
