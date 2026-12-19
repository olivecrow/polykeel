//! Local triangle queries, world instances and directed placement constraints.
pub mod assembly;
pub mod bvh;
pub mod placement;
mod triangle;

pub use assembly::*;
pub use bvh::*;
pub use placement::*;
pub use triangle::*;

type Result<T> = std::result::Result<T, polykeel_core::PolykeelError>;
