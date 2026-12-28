//! Verifying who the players are.

mod key;
mod session;

use md5::{Digest, Md5};
use uuid::Builder;
use waterlemon_common::GameProfile;

pub use key::{InvalidAnswer, KeyError, ServerKey, SharedSecret};
pub use session::{DISCOVERY_URL, SessionError, SessionService};

/// The profile of a player who is not verified. The ID depends only on the name.
pub fn offline_profile(name: &str) -> GameProfile {
    let digest = Md5::digest(format!("OfflinePlayer:{name}"));
    GameProfile {
        id: Builder::from_md5_bytes(digest.into()).into_uuid(),
        name: name.to_owned(),
        properties: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_id_matches_vanilla() {
        let profile = offline_profile("Player_1");

        assert_eq!(
            profile.id.to_string(),
            "914e9094-dd43-376a-a052-b63bf94389aa"
        );
        assert_eq!(profile.name, "Player_1");
        assert_eq!(profile.properties, []);
    }
}
