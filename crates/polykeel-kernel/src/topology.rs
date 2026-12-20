//! Boundary edits on one polygon mesh. All operations work on private
//! candidates, leaving the input and its external streams untouched on error.
use crate::*;
use polykeel_mesh::{Edge, edge_key};
use std::collections::BTreeSet;

mod bisect;
mod loop_cut;
pub use bisect::{Bisect, bisect, bisect_compat};
pub use loop_cut::{LoopCut, loop_cut};

fn validate_surface(mesh: &PolyMesh) -> Result<()> {
    let stats = surface_trimesh(mesh)?.check_manifold_stats()?;
    if stats.non_manifold_edges != 0
        || stats.non_manifold_vertices != 0
        || stats.inconsistent_winding != 0
        || stats.degenerate_faces != 0
    {
        return Err(error(
            Code::NonManifold,
            "edit would leave ambiguous or inconsistent faces",
        ));
    }
    Ok(())
}

fn new_face(
    out: &mut Generated,
    adjacent: usize,
    operation: &str,
    role: &str,
    material: Option<&MaterialSlotId>,
    tag: Option<&str>,
) -> Result<PolyFace> {
    let src = &out.mesh.faces[adjacent];
    let mut origin = record(
        operation,
        role,
        tag.into_iter().map(str::to_owned).collect(),
    )?;
    if role == "cut"
        && let Some(tag) = tag
    {
        // Preserve both ordinary face selection and the existing cut_boundary predicate.
        origin.tags.push(format!("cut_tag:{tag}"));
    }
    origin.owner = out
        .provenance
        .get(src.provenance)
        .ok_or_else(|| {
            error(
                Code::ProvenanceIncomplete,
                "missing adjacent face provenance",
            )
        })?
        .owner
        .clone();
    Ok(PolyFace {
        vertices: vec![],
        corners: vec![],
        provenance: out.provenance.intern(origin)?,
        face_group: Some(FaceGroupId::new(role)?),
        material_slot: material.unwrap_or(&src.material_slot).clone(),
    })
}

fn authored_channels(mesh: &PolyMesh) -> BTreeSet<String> {
    mesh.faces
        .iter()
        .flat_map(|f| &f.corners)
        .flat_map(|c| c.uvs.keys().cloned())
        .collect()
}

fn corner(channels: &BTreeSet<String>, uv: DVec2, color: Option<[f32; 4]>) -> CornerAttr {
    CornerAttr {
        color,
        uvs: channels.iter().map(|name| (name.clone(), uv)).collect(),
        normal: None,
    }
}

/// Connect two ordered rings by vertex ID. The offset indexes the second
/// ring before stepping forward or backward. Never guess or flip a correspondence.
pub fn bridge_loops(
    input: &Generated,
    first: &[u32],
    second: &[u32],
    offset: usize,
    reverse: bool,
    material: Option<&MaterialSlotId>,
    tag: Option<&str>,
) -> Result<Generated> {
    bridge_loops_compat(input, first, second, offset, reverse, material, tag, false)
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn bridge_loops_compat(
    input: &Generated,
    first: &[u32],
    second: &[u32],
    offset: usize,
    reverse: bool,
    material: Option<&MaterialSlotId>,
    tag: Option<&str>,
    legacy_snapshot: bool,
) -> Result<Generated> {
    let n = first.len();
    if n < 3 || n != second.len() || offset >= n {
        return Err(Invalid(
            "expected equal boundary rings and an in-range offset",
        ));
    }
    let vertices: BTreeSet<_> = first.iter().chain(second).copied().collect();
    if vertices.len() != 2 * n || vertices.iter().any(|&i| i as usize >= input.vertices.len()) {
        return Err(Invalid("expected disjoint simple boundary rings"));
    }
    editable(input)?;
    let adj = input.adjacency()?;
    let mut degree = vec![0u32; input.vertices.len()];
    for (&(a, b), incident) in &adj.incidence {
        if incident.len() == 1 {
            degree[a as usize] += 1;
            degree[b as usize] += 1;
        }
    }
    if vertices.iter().any(|&i| degree[i as usize] != 2) {
        return Err(Invalid("branched or incomplete boundary"));
    }
    let edge = |a, b| {
        let Some(&[h]) = adj.incidence.get(&edge_key(a, b)).map(Vec::as_slice) else {
            return Err(Invalid("ring must follow boundary edges"));
        };
        Ok(&adj.half_edges[h])
    };
    let other = |i: usize| second[(offset + if reverse { n - i } else { i }) % n];
    let flip = edge(first[0], first[1])?.vertex == first[0];
    let channels = if legacy_snapshot {
        authored_channels(input)
    } else {
        BTreeSet::new()
    };
    let mut out = input.clone();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b, c, d) = (first[i], first[j], other(j), other(i));
        let (left, right) = (edge(a, b)?, edge(d, c)?);
        if (left.vertex == a) != flip || (right.vertex == d) == flip {
            return Err(Invalid("incompatible boundary winding; check reverse"));
        }
        if adj.incidence.contains_key(&edge_key(a, d)) {
            return Err(Invalid("bridge connector already exists"));
        }
        let mut face = new_face(&mut out, left.face, "bridge_loops", "bridge", material, tag)?;
        let (u, v) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
        for (id, side, x, y) in [
            (a, left, u, 0.),
            (b, left, v, 0.),
            (c, right, v, 1.),
            (d, right, u, 1.),
        ] {
            let source = &input.faces[side.face];
            let index = if side.vertex == id {
                side.corner
            } else {
                adj.half_edges[side.next].corner
            };
            face.vertices.push(id);
            let adjacent = source.corners.get(index);
            let color = adjacent.and_then(|c| c.color);
            face.corners.push(if legacy_snapshot {
                corner(&channels, DVec2::new(x, y), color)
            } else {
                CornerAttr {
                    color,
                    uvs: adjacent.map(|c| c.uvs.clone()).unwrap_or_default(),
                    normal: None,
                }
            });
        }
        if flip {
            crate::reverse(&mut face);
        }
        if !channels.is_empty() {
            out.mesh.uv_seams.extend([edge_key(a, b), edge_key(c, d)]);
        }
        out.mesh.faces.push(face);
    }
    if !channels.is_empty() {
        out.mesh.uv_seams.insert(edge_key(first[0], other(0)));
    }
    validate_surface(&out)?;
    Ok(out)
}
