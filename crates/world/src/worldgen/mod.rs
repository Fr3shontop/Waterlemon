//! Terrain that is the same as that of vanilla 26.3 for the same seed.
//!
//! The results depend on the exact order of the calculations and on the
//! precision of every number, so do not simplify them.

use thiserror::Error;

pub use self::climate::{Biomes, blur_seed};
pub use self::overworld::Overworld;
pub use self::parameters::Parameters;
pub use self::proto::ProtoChunk;

mod aquifer;
mod biome;
mod carver;
mod climate;
mod density;
mod features;
mod noise;
pub(crate) mod overworld;
mod parameters;
mod proto;
mod random;
mod surface;
mod values;
pub mod volume;

/// The parameters in this version of the server do not fit to the code.
#[derive(Debug, Error)]
pub enum WorldgenError {
    #[error("the parameters of the world generator are damaged: {0}")]
    Damaged(#[from] serde_json::Error),
    #[error("the parameters of the world generator lack the {0}")]
    Missing(String),
    #[error("the parameters of the world generator contain {0}")]
    Invalid(&'static str),
}
