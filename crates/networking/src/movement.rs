//! The position of a player and the rules for changing it.

use waterlemon_common::{BlockPos, ChunkPos, Rotation, Vec3};
use waterlemon_protocol::play::{Clientbound, Movement};

// Vanilla limits of coordinates.
const MAX_HORIZONTAL: f64 = 3.0e7;
const MAX_VERTICAL: f64 = 2.0e7;
/// The longest way that a client can report at once, in blocks. The client
/// reports 20 times per second and the fastest fall is below 4 blocks per tick.
const MAX_STEP: f64 = 10.0;

/// The client sent coordinates that are not numbers.
#[derive(Debug, PartialEq, Eq)]
pub struct InvalidMovement;

pub struct PlayerPosition {
    position: Vec3,
    rotation: Rotation,
    teleport_id: i32,
    /// Until the client confirms the last teleport, it still reports positions
    /// from before.
    is_teleporting: bool,
}

impl PlayerPosition {
    pub fn new(position: Vec3, rotation: Rotation) -> Self {
        Self {
            position,
            rotation,
            teleport_id: 0,
            is_teleporting: false,
        }
    }

    pub fn chunk(&self) -> ChunkPos {
        BlockPos::from(self.position).into()
    }

    /// Puts the client where the server says that the player is.
    pub fn teleport(&mut self) -> Clientbound<'static> {
        self.teleport_id = self.teleport_id.wrapping_add(1);
        self.is_teleporting = true;
        Clientbound::PlayerPosition {
            teleport_id: self.teleport_id,
            position: self.position,
            rotation: self.rotation,
        }
    }

    /// Handles the confirmation of a teleport. Older ones do not count.
    ///
    /// The result is the same as for [`Self::apply`].
    pub fn confirm_teleport(
        &mut self,
        id: i32,
        movement: Movement,
    ) -> Result<bool, InvalidMovement> {
        if id != self.teleport_id {
            return Ok(true);
        }
        self.is_teleporting = false;
        self.apply(movement)
    }

    /// Moves the player if the movement is possible. Returns `false` if it is
    /// too fast, so that the client must be teleported back.
    ///
    /// Walking through blocks is not detected yet.
    pub fn apply(&mut self, movement: Movement) -> Result<bool, InvalidMovement> {
        let Movement { position, rotation } = movement;
        let is_valid = position.is_none_or(|to| [to.x, to.y, to.z].iter().all(|v| !v.is_nan()))
            && rotation.is_none_or(|to| to.yaw.is_finite() && to.pitch.is_finite());
        if !is_valid {
            return Err(InvalidMovement);
        }
        if self.is_teleporting {
            return Ok(true);
        }
        if let Some(Rotation { yaw, pitch }) = rotation {
            self.rotation = Rotation {
                yaw: yaw % 360.0,
                pitch: pitch.clamp(-90.0, 90.0),
            };
        }
        if let Some(to) = position {
            let to = Vec3 {
                x: to.x.clamp(-MAX_HORIZONTAL, MAX_HORIZONTAL),
                y: to.y.clamp(-MAX_VERTICAL, MAX_VERTICAL),
                z: to.z.clamp(-MAX_HORIZONTAL, MAX_HORIZONTAL),
            };
            let from = self.position;
            let squares = [to.x - from.x, to.y - from.y, to.z - from.z].map(|d| d * d);
            if squares.iter().sum::<f64>() > MAX_STEP * MAX_STEP {
                return Ok(false);
            }
            self.position = to;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOUTH: Rotation = Rotation {
        yaw: 0.0,
        pitch: 0.0,
    };

    fn at(x: f64) -> Vec3 {
        Vec3 { x, y: 0.0, z: 0.0 }
    }

    fn to(x: f64) -> Movement {
        Movement {
            position: Some(at(x)),
            rotation: None,
        }
    }

    #[test]
    fn small_steps_move_the_player_and_jumps_do_not() {
        let mut player = PlayerPosition::new(at(0.0), SOUTH);
        assert_eq!(player.apply(to(10.0)), Ok(true));
        assert_eq!(player.apply(to(20.1)), Ok(false));
        assert_eq!(player.position, at(10.0));
        assert_eq!(player.apply(to(f64::INFINITY)), Ok(false));
        assert_eq!(player.apply(to(f64::NAN)), Err(InvalidMovement));
        assert_eq!(player.position, at(10.0));
        assert_eq!(player.apply(to(-0.1)), Ok(false));
    }

    #[test]
    fn reports_from_before_a_teleport_are_ignored() {
        let mut player = PlayerPosition::new(at(0.0), SOUTH);
        player.teleport();
        player.teleport();

        assert_eq!(player.apply(to(5.0)), Ok(true));
        assert_eq!(player.confirm_teleport(1, to(5.0)), Ok(true));
        assert_eq!(player.position, at(0.0));
        // The confirmation already contains the next position.
        assert_eq!(player.confirm_teleport(2, to(1.0)), Ok(true));
        assert_eq!(player.position, at(1.0));
        // Even now nonsense is not accepted.
        player.teleport();
        assert_eq!(player.apply(to(f64::NAN)), Err(InvalidMovement));
    }

    #[test]
    fn rotation_is_normalized_and_must_be_finite() {
        let mut player = PlayerPosition::new(at(0.0), SOUTH);
        let look = |yaw, pitch| Movement {
            position: None,
            rotation: Some(Rotation { yaw, pitch }),
        };
        assert_eq!(player.apply(look(730.0, 100.0)), Ok(true));
        let expected = Rotation {
            yaw: 10.0,
            pitch: 90.0,
        };
        assert_eq!(player.rotation, expected);
        assert_eq!(player.apply(look(f32::INFINITY, 0.0)), Err(InvalidMovement));
        assert_eq!(player.apply(look(0.0, f32::NAN)), Err(InvalidMovement));
    }
}
