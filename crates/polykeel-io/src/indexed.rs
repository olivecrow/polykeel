//! Raw little-endian xyz + triangle buffers. The SDK can pass existing files,
//! avoiding an enormous JSON array and a second polygon copy.
use super::{Result, invalid};
use polykeel_core::DVec3;
use polykeel_mesh::{Edge, TriMesh};
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::{fs::File, io::Read, path::Path};

// Read into the typed destination. Pod guarantees that every bit pattern is
// valid. Numeric, index and geometry checks still run on publication.
fn records<T: bytemuck::Pod>(path: &Path) -> Result<Vec<T>> {
    let mut file = File::open(path).map_err(invalid)?;
    let size = file.metadata().map_err(invalid)?.len();
    let width = std::mem::size_of::<T>() as u64;
    if !size.is_multiple_of(width) || size / width > u32::MAX as u64 {
        return Err(invalid(format!(
            "invalid {width}-byte record count in {}",
            path.display()
        )));
    }
    let n = (size / width) as usize;
    let mut result = Vec::new();
    result.try_reserve_exact(n).map_err(invalid)?;
    result.resize(n, T::zeroed());
    for block in bytemuck::cast_slice_mut(&mut result).chunks_mut(4 * 1024 * 1024) {
        file.read_exact(block).map_err(invalid)?;
    }
    if file.read(&mut [0]).map_err(invalid)? != 0 {
        return Err(invalid("input grew during read"));
    }
    Ok(result)
}

pub fn read_indexed_mesh(positions: &Path, triangles: &Path) -> Result<TriMesh> {
    let read_pos = || records::<DVec3>(positions);
    let read_tri = || records::<[u32; 3]>(triangles);
    let (positions, indices) = if positions.metadata().is_ok_and(|m| m.len() >= 4 << 20) {
        rayon::join(read_pos, read_tri)
    } else {
        (read_pos(), read_tri())
    };
    let mut mesh = TriMesh {
        positions: positions?,
        indices: indices?,
        ..Default::default()
    };
    if cfg!(target_endian = "big") {
        for p in &mut mesh.positions {
            *p = DVec3::from_array(
                p.to_array()
                    .map(|x| f64::from_bits(x.to_bits().swap_bytes())),
            );
        }
        for t in &mut mesh.indices {
            *t = t.map(u32::from_le);
        }
    }
    Ok(mesh)
}

pub fn read_indexed_edges(path: &Path) -> Result<Vec<Edge>> {
    Ok(records::<[u32; 2]>(path)?
        .into_iter()
        .map(|[a, b]| (u32::from_le(a), u32::from_le(b)))
        .collect())
}

#[derive(Serialize, Deserialize, Debug)]
pub struct IndexedFiles {
    pub positions: PathBuf,
    pub triangles: PathBuf,
    pub edges: PathBuf,
    pub vertices: usize,
    pub triangle_count: usize,
    pub loose_edges: usize,
}

fn write_records<const N: usize>(
    path: &Path,
    records: impl Iterator<Item = [u8; N]>,
) -> Result<()> {
    let mut output =
        BufWriter::with_capacity(1024 * 1024, File::create_new(path).map_err(invalid)?);
    for bytes in records {
        output.write_all(&bytes).map_err(invalid)?;
    }
    output.flush().map_err(invalid)
}

/// Publish a new version and replace the current manifest only after all
/// three streams have been flushed. Empty face and wire streams are valid.
pub fn publish_indexed_mesh(dir: &Path, mesh: &TriMesh, edges: &[Edge]) -> Result<IndexedFiles> {
    let stage = crate::publish::Stage::new(dir)?;
    let path = |name: &str| dir.join(stage.relative(name));
    let result = IndexedFiles {
        positions: path("positions.f64"),
        triangles: path("triangles.u32"),
        edges: path("edges.u32"),
        vertices: mesh.positions.len(),
        triangle_count: mesh.indices.len(),
        loose_edges: edges.len(),
    };
    write_records(
        &stage.dir.join("positions.f64"),
        mesh.positions
            .iter()
            .flat_map(|p| p.to_array())
            .map(f64::to_le_bytes),
    )?;
    write_records(
        &stage.dir.join("triangles.u32"),
        mesh.indices.iter().flatten().copied().map(u32::to_le_bytes),
    )?;
    write_records(
        &stage.dir.join("edges.u32"),
        edges
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .map(u32::to_le_bytes),
    )?;
    stage.commit(&result, &dir.join("indexed.json"))?;
    Ok(result)
}
