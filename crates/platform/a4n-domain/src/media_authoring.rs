//! Project-owned narrative adaptation. Film shots are optional provenance,
//! never the identity of a game's scene or a comic's panel.

pub mod contracts;
pub mod legacy;
mod source;
pub mod validation;

pub use contracts::*;
pub use source::*;
pub use validation::*;
