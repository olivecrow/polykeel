mod polygon;
mod profile;
mod provenance;
mod triangle;

pub use polygon::*;
pub use profile::Profile2D;
pub use provenance::*;
pub use triangle::*;

use polykeel_core::PolykeelError;
type Result<T> = std::result::Result<T, PolykeelError>;

pub type Edge = (u32, u32);

pub fn edge_key(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}
