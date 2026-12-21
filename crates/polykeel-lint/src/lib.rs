//! Typed geometric evidence. The engine binds checks to revisions and diagnostics.
pub mod asset;
pub mod contact;
pub mod coplanar;
pub mod floor_gap;
pub mod lod;
mod planar;
pub mod planar_redundancy;
pub mod sweep;
pub mod topology;

pub use contact::*;
pub use coplanar::*;
pub use floor_gap::*;
pub use lod::*;
pub use planar_redundancy::*;
pub use sweep::*;
pub use topology::*;

type Result<T> = std::result::Result<T, polykeel_core::PolykeelError>;
