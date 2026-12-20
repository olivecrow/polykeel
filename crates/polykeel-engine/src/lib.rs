//! In-process scene transactions, incremental evaluation and windowless output.
#![forbid(unsafe_code)]
pub mod asset;
pub mod audit;
mod cache;
mod check;
mod checkpoint;
mod compile;
mod direct;
mod eval;
mod frames;
mod indexed;
mod inspect;
mod modifiers;
mod nodes;
mod patch;
mod placement;
mod prefab;
mod review;
mod scatter;
mod selector;
mod session;
mod transfer;

pub use cache::{
    EditEffect, EditReport, EvalSummary, EvaluatedPart, ProjectionCounts, WorldAssembly,
};
pub use check::CheckReport;
pub use compile::{BakeRequest, CompileRequest, CompileResult};
pub use indexed::{IndexedInfo, IndexedInput};
pub use inspect::InspectResult;
pub use placement::{PathOrientation, SamplePathRequest};
pub use polykeel_core::{PolykeelError, ReviewRevision, Revision};
pub use polykeel_ir::{
    CompactPatchRequest, InspectRequest, PatchRequest, PatchResult, ReviewPatchRequest,
    ReviewPatchResult, SceneDocument, ValidateRequest,
};
pub use scatter::{ScatterRequest, ScatterResult, SurfacePlacement};
pub use selector::{EdgeSelectionStats, Selection};
pub use session::*;

use polykeel_core::*;
use polykeel_io as io;
use polykeel_ir::*;
use polykeel_kernel as k;
use polykeel_mesh::{Edge, PolyMesh, Profile2D, TriMesh};
use polykeel_spatial::{self as spatial, AssemblyKey, PlacedPart};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
pub type Result<T> = std::result::Result<T, PolykeelError>;

fn error(code: DiagnosticCode, msg: impl std::fmt::Display) -> PolykeelError {
    PolykeelError::Diagnostic {
        code,
        message: msg.to_string(),
    }
}
fn invalid(msg: impl std::fmt::Display) -> PolykeelError {
    error(DiagnosticCode::InvalidGeometry, msg)
}
fn digest(value: &impl Serialize) -> Result<ContentHash> {
    Ok(ContentHash::from_bytes(
        &serde_json::to_vec(value).map_err(invalid)?,
    ))
}
// A wire edit can renumber every subsequent edge while leaving the entire
// triangle soup unchanged. Retain legacy hashes for wire-free nets.
fn element_hash(geometry: ContentHash, edges: impl Iterator<Item = Edge>) -> Result<ContentHash> {
    let mut wires = edges.peekable();
    if wires.peek().is_none() {
        return Ok(geometry);
    }
    digest(&(geometry, wires.collect::<Vec<_>>()))
}
fn name<T: Serialize>(item: T) -> String {
    json!(item).as_str().unwrap_or_default().to_owned()
}
fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| invalid(format!("{}: {e}", path.display())))
}
fn resource<'a>(doc: &'a SceneDocument, id: &str) -> Result<&'a ResourceDef> {
    doc.resources
        .get(id)
        .ok_or_else(|| invalid(format!("missing resource {id}")))
}
fn checked_hash(data: &[u8], res: &ResourceDef) -> Result<ContentHash> {
    let hash = ContentHash::from_bytes(data);
    if res.hash.is_some_and(|h| h != hash) {
        return Err(invalid(format!("resource digest mismatch: {}", res.uri)));
    }
    Ok(hash)
}
fn tile_size(size: Option<&TileSize>) -> DVec2 {
    match size {
        Some(TileSize::Uniform(n)) => DVec2::splat(*n),
        Some(TileSize::Pair(v)) => *v,
        None => DVec2::ONE,
    }
}
fn key(id: &PartId) -> AssemblyKey {
    id.clone().into()
}
fn qualified(k: &AssemblyKey) -> String {
    match &k.scene_instance {
        Some(s) => format!("{s}/{}", k.part_id),
        None => k.part_id.to_string(),
    }
}
