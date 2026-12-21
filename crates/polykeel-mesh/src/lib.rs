mod editable;
mod polygon;
mod profile;
mod provenance;
mod triangle;

pub use editable::*;
pub use polygon::*;
pub use profile::Profile2D;
pub use provenance::*;
pub use triangle::*;

use polykeel_core::PolykeelError;
type Result<T> = std::result::Result<T, PolykeelError>;

pub type Edge = (u32, u32);

#[inline]
pub fn edge_key(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}

/// Canonical undirected boundary of one polygon, including the closing edge.
pub fn loop_edges(ids: &[u32]) -> impl Iterator<Item = Edge> + '_ {
    ids.iter()
        .zip(ids.iter().cycle().skip(1))
        .map(|(&a, &b)| edge_key(a, b))
}
