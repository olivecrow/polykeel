//! Raw little-endian xyz + triangle buffers. The SDK can pass existing files,
//! avoiding an enormous JSON array and a second polygon copy.
use super::{Result, invalid};
use polykeel_core::DVec3;
use polykeel_mesh::{Edge, TriMesh};
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

fn records<T, const N: usize>(path: &Path, convert: impl Fn(&[u8; N]) -> T) -> Result<Vec<T>> {
    let file = File::open(path).map_err(invalid)?;
    let size = file.metadata().map_err(invalid)?.len();
    if !size.is_multiple_of(N as u64) || size / (N as u64) > u32::MAX as u64 {
        return Err(invalid(format!(
            "invalid {N}-byte record count in {}",
            path.display()
        )));
    }
    let n = (size / (N as u64)) as usize;
    let mut input = BufReader::with_capacity(1024 * 1024, file);
    let mut result = vec![];
    result.try_reserve_exact(n).map_err(invalid)?;
    let mut data = [0; N];
    for _ in 0..n {
        input.read_exact(&mut data).map_err(invalid)?;
        result.push(convert(&data));
    }
    if input.read(&mut [0]).map_err(invalid)? != 0 {
        return Err(invalid("input grew during read"));
    }
    Ok(result)
}

pub fn read_indexed_mesh(positions: &Path, triangles: &Path) -> Result<TriMesh> {
    let positions = records::<_, 24>(positions, |bytes| {
        DVec3::from_array(std::array::from_fn(|i| {
            f64::from_le_bytes(bytes[8 * i..8 * i + 8].try_into().unwrap())
        }))
    })?;
    let indices = records::<_, 12>(triangles, |bytes| {
        std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
    })?;
    Ok(TriMesh {
        positions,
        indices,
        ..Default::default()
    })
}

pub fn read_indexed_edges(path: &Path) -> Result<Vec<Edge>> {
    records::<_, 8>(path, |bytes| {
        (
            u32::from_le_bytes(bytes[..4].try_into().unwrap()),
            u32::from_le_bytes(bytes[4..].try_into().unwrap()),
        )
    })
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
