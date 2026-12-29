//! Verifying who the players are.

mod key;
mod session;

pub use key::{InvalidAnswer, KeyError, ServerKey, SharedSecret};
pub use session::{DISCOVERY_URL, SessionError, SessionService};
