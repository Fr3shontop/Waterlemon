//! How players get hurt and recover.

pub const MAX_HEALTH: f32 = 20.0;
/// Ticks after a hit until the next one counts in full
const BREAK: u8 = 10;
/// Ticks until a hurt player gets a point back. Nobody is hungry yet.
const REGENERATION: u8 = 80;
/// Ticks until the body of a dead player disappears
const DEATH_TIME: u8 = 20;
/// Falls over this height do not hurt.
const SAFE_HEIGHT: f64 = 3.0;

#[derive(Debug)]
pub struct Health {
    points: f32,
    /// Ticks in which only stronger hits count
    cooldown: u8,
    last_damage: f32,
    /// Ticks since the last point came back
    recovering: u8,
    /// Ticks since the death
    dead_for: u8,
}

impl Default for Health {
    fn default() -> Self {
        Self {
            points: MAX_HEALTH,
            cooldown: 0,
            last_damage: 0.0,
            recovering: 0,
            dead_for: 0,
        }
    }
}

/// The part of a hit that counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub damage: f32,
    /// Whether it is more than a stronger version of the hit before
    pub is_new: bool,
}

impl Health {
    /// The health of a player who comes back. The body of a dead one is not
    /// shown again.
    pub fn with_points(points: f32) -> Self {
        let points = if points.is_nan() { MAX_HEALTH } else { points };
        let points = points.clamp(0.0, MAX_HEALTH);
        Self {
            points,
            dead_for: if points > 0.0 { 0 } else { DEATH_TIME },
            ..Self::default()
        }
    }

    pub fn points(&self) -> f32 {
        self.points
    }

    pub fn is_dead(&self) -> bool {
        self.points <= 0.0
    }

    /// Whether the body has disappeared.
    pub fn is_gone(&self) -> bool {
        self.dead_for >= DEATH_TIME
    }

    /// Decides how much of a hit counts. Right after another one it is only what
    /// it has more.
    pub fn hit(&mut self, damage: f32) -> Option<Hit> {
        let is_new = self.cooldown == 0;
        let before = if is_new { 0.0 } else { self.last_damage };
        if damage <= before {
            return None;
        }
        if is_new {
            self.cooldown = BREAK;
        }
        self.last_damage = damage;
        Some(Hit {
            damage: damage - before,
            is_new,
        })
    }

    pub fn lose(&mut self, points: f32) {
        self.points = (self.points - points).max(0.0);
    }

    pub fn tick(&mut self) {
        self.cooldown = self.cooldown.saturating_sub(1);
        if self.is_dead() {
            self.dead_for = self.dead_for.saturating_add(1);
        } else if self.points < MAX_HEALTH {
            self.recovering += 1;
            if self.recovering >= REGENERATION {
                self.recovering = 0;
                self.points = (self.points + 1.0).min(MAX_HEALTH);
            }
        } else {
            self.recovering = 0;
        }
    }
}

/// What armor leaves of the damage.
pub fn after_armor(damage: f32, armor: f32, toughness: f32) -> f32 {
    let protection = armor - damage / (2.0 + toughness / 4.0);
    damage * (1.0 - protection.clamp(armor * 0.2, 20.0) / 25.0)
}

/// The damage of a fall. Soft blocks take a part of it.
pub fn fall_damage(height: f64, factor: f64) -> f32 {
    ((height + 1.0e-6 - SAFE_HEIGHT) * factor).floor().max(0.0) as f32
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn assert_near(value: f32, expected: f32) {
        assert!((value - expected).abs() < 1.0e-4, "{value} {expected}");
    }

    #[test]
    fn hits_right_after_another_only_count_if_they_are_stronger() {
        let mut health = Health::default();
        let hit =
            |health: &mut Health, damage| health.hit(damage).map(|hit| (hit.damage, hit.is_new));
        assert_eq!(hit(&mut health, 3.0), Some((3.0, true)));
        assert_eq!(hit(&mut health, 3.0), None);
        for _ in 0..9 {
            health.tick();
        }
        assert_eq!(hit(&mut health, 2.0), None);
        assert_eq!(hit(&mut health, 5.0), Some((2.0, false)));
        assert_eq!(hit(&mut health, 5.0), None);
        // The stronger hit does not make the break longer.
        health.tick();
        assert_eq!(hit(&mut health, 1.0), Some((1.0, true)));
    }

    #[test]
    fn health_comes_back_slowly() {
        let mut health = Health::default();
        health.lose(1.5);
        let mut after = |ticks| {
            for _ in 0..ticks {
                health.tick();
            }
            health.points()
        };
        assert_near(after(79), 18.5);
        assert_near(after(1), 19.5);
        assert_near(after(79), 19.5);
        // Never more than at the start
        assert_near(after(1), 20.0);
        assert_near(after(200), 20.0);
    }

    #[test]
    fn dead_players_stay_dead() {
        let mut health = Health::default();
        health.lose(19.5);
        assert!(!health.is_dead());
        health.lose(3.0);
        assert!(health.is_dead() && !health.is_gone());
        assert_near(health.points(), 0.0);
        for _ in 0..19 {
            health.tick();
        }
        assert!(!health.is_gone());
        health.tick();
        assert!(health.is_gone());
        for _ in 0..1000 {
            health.tick();
        }
        assert_near(health.points(), 0.0);
        assert!(health.is_dead() && health.is_gone());
    }

    #[test]
    fn armor_takes_a_part_of_the_damage() {
        // Without armor, leather, iron, diamond and more than there is
        for (damage, armor, toughness, expected) in [
            (10.0, 0.0, 0.0, 10.0),
            (7.0, 7.0, 0.0, 6.02),
            (4.0, 15.0, 0.0, 1.92),
            (10.0, 20.0, 8.0, 3.0),
            (100.0, 20.0, 0.0, 84.0),
            (1.0, 30.0, 20.0, 0.2),
        ] {
            assert_near(after_armor(damage, armor, toughness), expected);
        }
    }

    #[test]
    fn falls_of_more_than_three_blocks_hurt() {
        for (height, factor, expected) in [
            (3.0, 1.0, 0.0),
            (3.99, 1.0, 0.0),
            (4.0, 1.0, 1.0),
            (23.5, 1.0, 20.0),
            (23.0, 0.2, 4.0),
            (100.0, 0.0, 0.0),
        ] {
            assert_near(fall_damage(height, factor), expected);
        }
    }
}
