//! Terrain that is the same as that of vanilla 26.3 for the same seed.
//!
//! The results depend on the exact order of the calculations and on the
//! precision of every number, so do not simplify them.

use thiserror::Error;

pub mod aquifer;
pub mod biome;
pub mod carver;
pub mod climate;
pub mod density;
mod features;
pub mod noise;
pub mod overworld;
pub mod parameters;
pub mod proto;
pub mod random;
pub mod surface;
pub mod values;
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
