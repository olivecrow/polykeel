use crate::*;
use glam::DQuat;
use polykeel_core::{CancelToken, Transform3};
use polykeel_mesh::{Edge, edge_key};
use std::collections::BTreeSet;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SolidifyMode {
    Planar,
    Shell,
}

pub(crate) fn geometric_normals(m: &PolyMesh) -> Result<Vec<DVec3>> {
    let mut normals = vec![DVec3::ZERO; m.vertices.len()];
    for f in &m.faces {
        let ids = &f.vertices;
        let n = normal(&m.vertices, ids)?;
        for (i, &id) in ids.iter().enumerate() {
            let p = m.vertices[id as usize];
            let a = m.vertices[ids[(i + 1) % ids.len()] as usize] - p;
            let b = m.vertices[ids[(i + ids.len() - 1) % ids.len()] as usize] - p;
            let mut angle = a.cross(b).length().atan2(a.dot(b));
            if a.cross(b).dot(n) < 0. {
                angle = std::f64::consts::TAU - angle;
            }
            normals[id as usize] += angle * n;
        }
    }
    normals.into_iter().map(unit).collect()
}

fn copy_edges(m: &PolyMesh, out: &mut PolyMesh, map: impl Fn(u32) -> u32) {
    let e = |(a, b): Edge| edge_key(map(a), map(b));
    out.loose_edges.extend(m.loose_edges.iter().copied().map(e));
    out.uv_seams.extend(m.uv_seams.iter().copied().map(e));
    out.hard_edges.extend(m.hard_edges.iter().copied().map(e));
    out.edge_creases
        .extend(m.edge_creases.iter().map(|(&k, &s)| (e(k), s)));
}

pub fn solidify(
    m: &PolyMesh,
    mode: SolidifyMode,
    thickness: f64,
    offset: f64,
    fill_rim: bool,
) -> Result<PolyMesh> {
    editable(m)?;
    positive(&[thickness])?;
    let invalid = || {
        error(
            Code::SolidifyInvalidBoundary,
            "invalid skin, boundary or plane",
        )
    };
    let adj = m.adjacency()?;
    if !(-1.0..=1.).contains(&offset) || m.faces.is_empty() {
        return Err(invalid());
    }
    let mut boundary = BTreeSet::new();
    let mut rim = vec![];
    for edges in adj.incidence.values() {
        let h = &adj.half_edges[edges[0]];
        if edges.len() == 1 {
            if !boundary.insert(h.vertex) {
                return Err(invalid());
            }
            rim.push((h.vertex, adj.half_edges[h.next].vertex, h.face, h.corner));
        } else if h.twin.is_none() {
            return Err(invalid());
        }
    }
    let normals = geometric_normals(m)?;
    let p = m.vertices[0];
    if mode == SolidifyMode::Planar
        && (rim.is_empty()
            || m.vertices.iter().zip(&normals).any(|(&v, &n)| {
                (v - p).dot(normals[0]).abs() > 1e-6 || n.dot(normals[0]) < 1. - 1e-9
            }))
    {
        return Err(invalid());
    }
    let count = m.vertices.len() as u32;
    let mut out = PolyMesh {
        anchors: m.anchors.clone(),
        ..Default::default()
    };
    for sign in [-1., 1.] {
        let d = thickness * (offset + sign) * 0.5;
        let base = out.vertices.len() as u32;
        out.vertices
            .extend(m.vertices.iter().zip(&normals).map(|(&p, &n)| p + n * d));
        copy_edges(m, &mut out, |i| base + i);
        for f in &m.faces {
            let mut g = f.clone();
            for i in &mut g.vertices {
                *i += base;
            }
            if normal(&out.vertices, &g.vertices)?.dot(normal(&m.vertices, &f.vertices)?) <= 0. {
                return Err(error(Code::SolidifySelfIntersection, "skin inversion"));
            }
            if sign < 0. {
                reverse(&mut g);
            }
            for c in &mut g.corners {
                c.normal = None;
            }
            g.face_group = Some(FaceGroupId::new(if sign < 0. {
                "skin.inner"
            } else {
                "skin.outer"
            })?);
            out.faces.push(g);
        }
    }
    if fill_rim {
        for (a, b, f, i) in rim {
            let face = &m.faces[f];
            let mut g = subset(
                face,
                &[
                    i,
                    (i + 1) % face.vertices.len(),
                    (i + 1) % face.vertices.len(),
                    i,
                ],
            );
            g.vertices = vec![a, b, b + count, a + count];
            for c in &mut g.corners {
                c.normal = None;
            }
            g.face_group = Some(FaceGroupId::new("rim")?);
            out.faces.push(g);
        }
    }
    // Offset normals on a curved skin need not lie in one plane.
    if mode == SolidifyMode::Shell {
        let faces = std::mem::take(&mut out.faces);
        out.faces.reserve(faces.len());
        for f in faces {
            if warped(&out.vertices, &f) {
                out.faces
                    .extend([subset(&f, &[0, 1, 2]), subset(&f, &[0, 2, 3])]);
            } else {
                out.faces.push(f);
            }
        }
    }
    Ok(out)
}
/// Reflect the input. With weld_seam, also retain the original and stitch
/// corresponding boundary vertices lying on the plane.
pub fn mirror(
    m: &PolyMesh,
    plane_origin: DVec3,
    plane_normal: DVec3,
    weld_seam: bool,
) -> Result<PolyMesh> {
    editable(m)?;
    let n = unit(plane_normal)?;
    if !plane_origin.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    let adj = m.adjacency()?;
    let boundary: BTreeSet<_> = adj
        .incidence
        .iter()
        .filter(|(_, v)| v.len() == 1)
        .flat_map(|(&(a, b), _)| [a, b])
        .collect();
    let mut out = if weld_seam {
        m.clone()
    } else {
        PolyMesh::default()
    };
    let reflect = |v: DVec3| v - 2. * n * n.dot(v);
    let mut ids = vec![];
    for (i, &v) in m.vertices.iter().enumerate() {
        let p = v - plane_origin;
        if weld_seam && boundary.contains(&(i as u32)) && p.dot(n).abs() <= 1e-6 {
            ids.push(i as u32);
        } else {
            ids.push(out.vertices.len() as u32);
            out.vertices.push(plane_origin + reflect(p));
        }
    }
    copy_edges(m, &mut out, |i| ids[i as usize]);
    for f in &m.faces {
        let mut g = f.clone();
        reverse(&mut g);
        for i in &mut g.vertices {
            *i = ids[*i as usize];
        }
        for c in &mut g.corners {
            c.normal = c.normal.map(reflect);
        }
        out.faces.push(g);
    }
    if weld_seam {
        let stats = surface_trimesh(&out)?.check_manifold_stats()?;
        if stats.non_manifold_vertices + stats.non_manifold_edges + stats.inconsistent_winding > 0 {
            return Err(error(Code::NonManifold, "mirror seam"));
        }
    }
    Ok(out)
}
fn occurrences(n: usize) -> Result<()> {
    if n == 0 || n > 10000 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "array count outside 1..=10000",
        ));
    }
    Ok(())
}
pub fn linear_array(count: usize, step: DVec3) -> Result<Vec<Transform3>> {
    occurrences(count)?;
    if !step.is_finite() || (count > 1 && step == DVec3::ZERO) {
        return Err(Invalid("array step"));
    }
    Ok((0..count)
        .map(|i| Transform3 {
            translation: step * i as f64,
            ..Default::default()
        })
        .collect())
}
pub fn grid_array(count: [usize; 3], step: DVec3) -> Result<Vec<Transform3>> {
    let [x, y, z] = count;
    occurrences(x.saturating_mul(y).saturating_mul(z))?;
    if !step.is_finite() || (0..3).any(|i| count[i] > 1 && step[i] == 0.) {
        return Err(Invalid("invalid grid step"));
    }
    Ok((0..x * y * z)
        .map(|i| Transform3 {
            translation: DVec3::new((i % x) as f64, (i / x % y) as f64, (i / x / y) as f64) * step,
            ..Default::default()
        })
        .collect())
}
pub fn radial_array(
    center: DVec3,
    axis: DVec3,
    count: usize,
    angle_deg: f64,
    include_end: bool,
) -> Result<Vec<Transform3>> {
    occurrences(count)?;
    let axis = unit(axis)?;
    if !(center.is_finite() && 0. < angle_deg.abs() && angle_deg.abs() <= 360.) {
        return Err(Invalid("invalid radial array"));
    }
    let denom = count - usize::from(include_end && count > 1 && angle_deg.abs() != 360.);
    Ok((0..count)
        .map(|i| {
            let rotation =
                DQuat::from_axis_angle(axis, angle_deg.to_radians() * i as f64 / denom as f64);
            Transform3 {
                translation: center - rotation * center,
                rotation,
                ..Default::default()
            }
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CsgOp {
    Union,
    Subtract,
    Intersect,
}
#[derive(Clone, Copy)]
pub struct CsgInput<'a> {
    pub mesh: &'a TriMesh,
    pub provenance: Option<&'a ProvenanceTable>,
}
#[derive(Debug)]
pub struct CsgResult {
    pub mesh: TriMesh,
    pub provenance: ProvenanceTable,
    /// (operand index, source triangle) per output triangle.
    pub sources: Vec<(usize, usize)>,
}
impl std::ops::Deref for CsgResult {
    type Target = TriMesh;
    fn deref(&self) -> &TriMesh {
        &self.mesh
    }
}
pub trait CsgBackend {
    fn evaluate(
        &self,
        op: CsgOp,
        inputs: &[CsgInput<'_>],
        cut_tag: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<CsgResult>;
}
pub struct RustManifoldCsg;
/// Bare meshes have local numeric provenance only. Use CsgBackend::evaluate
/// with source tables for named owner, feature and tag propagation.
pub fn csg_boolean(
    op: CsgOp,
    base: &TriMesh,
    cutters: &[&TriMesh],
    cut_tag: Option<&str>,
) -> Result<CsgResult> {
    let inputs: Vec<_> = std::iter::once(base)
        .chain(cutters.iter().copied())
        .map(|mesh| CsgInput {
            mesh,
            provenance: None,
        })
        .collect();
    RustManifoldCsg.evaluate(op, &inputs, cut_tag, &CancelToken::new())
}
#[cfg(not(feature = "csg-rust"))]
impl CsgBackend for RustManifoldCsg {
    fn evaluate(
        &self,
        _: CsgOp,
        _: &[CsgInput<'_>],
        _: Option<&str>,
        _: &CancelToken,
    ) -> Result<CsgResult> {
        Err(error(Code::CsgBackendFailure, "csg-rust disabled"))
    }
}
#[cfg(feature = "csg-rust")]
fn source_record(input: CsgInput<'_>, slot: usize, face: usize) -> Result<ProvenanceRecord> {
    let id = input.mesh.face_provenance.get(face);
    if let Some(table) = input.provenance {
        return id
            .and_then(|&i| table.get(i))
            .cloned()
            .ok_or_else(|| error(Code::ProvenanceIncomplete, "unknown CSG provenance"));
    }
    let op = if slot == 0 {
        "base".to_owned()
    } else {
        format!("cutter.{slot}")
    };
    let role = input
        .mesh
        .face_groups
        .get(face)
        .and_then(|v| v.as_ref())
        .map_or("surface", |g| g.as_str());
    let mut r = record(&op, role, vec![])?;
    r.origin = FeatureId::new(format!("{op}.face.{}", id.map_or(face as u32, |p| p.0)))?;
    Ok(r)
}

#[cfg(feature = "csg-rust")]
impl CsgBackend for RustManifoldCsg {
    fn evaluate(
        &self,
        op: CsgOp,
        inputs: &[CsgInput<'_>],
        cut_tag: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<CsgResult> {
        use manifold_rust::{
            manifold::Manifold,
            types::{Error, MeshGL64, OpType},
        };
        cancel.check()?;
        let Some(base) = inputs.first() else {
            return Err(error(Code::CsgInvalidInput, "missing base"));
        };
        let mut solids = Vec::with_capacity(inputs.len());
        let first = Manifold::reserve_ids(inputs.len() as u32);
        for (slot, input) in inputs.iter().enumerate() {
            cancel.check()?;
            let m = input.mesh;
            m.validate()?;
            if !m.check_manifold_stats()?.is_closed_manifold() || m.signed_volume()? <= 0. {
                return Err(error(
                    Code::CsgInvalidInput,
                    format!("operand {slot} is not an outward closed solid"),
                ));
            }
            if !m.corner_uvs.keys().eq(base.mesh.corner_uvs.keys())
                || m.corner_colors.is_empty() != base.mesh.corner_colors.is_empty()
            {
                return Err(error(
                    Code::UvRebindRequired,
                    "incompatible CSG corner streams",
                ));
            }
            let gl = MeshGL64 {
                num_prop: 3,
                tolerance: 1e-6,
                vert_properties: m.positions.iter().flat_map(|p| p.to_array()).collect(),
                tri_verts: m.indices.iter().flatten().map(|&i| i as u64).collect(),
                run_index: vec![0, (m.indices.len() * 3) as u64],
                run_original_id: vec![first + slot as u32],
                face_id: (0..m.indices.len() as u64).collect(),
                ..Default::default()
            };
            let s = Manifold::from_mesh_gl64(&gl);
            if s.status() != Error::NoError {
                return Err(error(
                    Code::CsgInvalidInput,
                    format!("operand {slot}: {:?}", s.status()),
                ));
            }
            solids.push(s);
        }
        cancel.check()?;
        let mode = match op {
            CsgOp::Union => OpType::Add,
            CsgOp::Subtract => OpType::Subtract,
            CsgOp::Intersect => OpType::Intersect,
        };
        // Disjoint tools can be composed without any intersections. One cut
        // avoids repeatedly triangulating the same planar base between tools.
        let solid = if op == CsgOp::Subtract && solids.len() > 2 {
            let bounds: Vec<_> = inputs[1..]
                .iter()
                .map(|s| s.mesh.compute_aabb().unwrap())
                .collect();
            let disjoint = bounds.iter().enumerate().all(|(i, a)| {
                bounds[..i]
                    .iter()
                    .all(|b| a.min.cmpgt(b.max).any() || b.min.cmpgt(a.max).any())
            });
            let tools = if disjoint {
                Manifold::compose(&solids[1..])
            } else {
                Manifold::batch_boolean(&solids[1..], OpType::Add)
            };
            cancel.check()?;
            if tools.status() != Error::NoError {
                return Err(error(Code::CsgBackendFailure, "cutter union failed"));
            }
            solids[0].difference(&tools)
        } else {
            Manifold::batch_boolean(&solids, mode)
        };
        cancel.check()?;
        if solid.status() != Error::NoError {
            return Err(error(
                Code::CsgBackendFailure,
                format!("manifold-rust: {:?}", solid.status()),
            ));
        }
        let gl = solid.get_mesh_gl64(-1);
        let mut mesh = TriMesh {
            positions: (0..gl.num_vert())
                .map(|i| gl.get_vert_pos(i).into())
                .collect(),
            ..Default::default()
        };
        let mut provenance = ProvenanceTable::default();
        let mut sources = vec![];
        let unmapped = || {
            error(
                Code::ProvenanceIncomplete,
                "unresolved manifold run or face",
            )
        };
        let base_owner = source_record(*base, 0, 0)?.owner;
        for (&id, range) in gl.run_original_id.iter().zip(gl.run_index.windows(2)) {
            cancel.check()?;
            let slot = id.checked_sub(first).ok_or_else(unmapped)? as usize;
            let input = *inputs.get(slot).ok_or_else(unmapped)?;
            let m = input.mesh;
            let cut = op == CsgOp::Subtract && slot != 0;
            for t in range[0] as usize / 3..range[1] as usize / 3 {
                let f = *gl.face_id.get(t).ok_or_else(unmapped)? as usize;
                let orig = *m.indices.get(f).ok_or_else(unmapped)?;
                let mut r = source_record(input, slot, f)?;
                if cut {
                    r.owner = base_owner.clone();
                    r.role = "cut".into();
                    if let Some(tag) = cut_tag
                        && !r.tags.iter().any(|v| v == tag)
                    {
                        r.tags.push(tag.into());
                    }
                }
                r.operation = format!("csg.{op:?}").to_lowercase();
                r.mapping_quality = MappingQuality::Traced;
                r.mapping_shape = MappingShape::Split;
                mesh.face_provenance.push(provenance.intern(r)?);
                mesh.face_groups.push(if cut {
                    Some(FaceGroupId::new("cut")?)
                } else {
                    m.face_groups.get(f).cloned().flatten()
                });
                mesh.face_materials.push(
                    m.face_materials
                        .get(f)
                        .cloned()
                        .unwrap_or(MaterialSlotId::new("default")?),
                );
                sources.push((slot, f));
                let tri = gl.get_tri_verts(t).map(|v| v as u32);
                mesh.indices.push(tri);
                let [a, b, c] = orig.map(|i| m.positions[i as usize]);
                let n = (b - a).cross(c - a);
                let inv = n / n.length_squared();
                for v in tri {
                    let p = mesh.positions[v as usize];
                    let w1 = (p - a).cross(c - a).dot(inv);
                    let w2 = (b - a).cross(p - a).dot(inv);
                    let w0 = 1. - w1 - w2;
                    let j = 3 * f;
                    for (name, uv) in &m.corner_uvs {
                        mesh.corner_uvs
                            .entry(name.clone())
                            .or_default()
                            .push(w0 * uv[j] + w1 * uv[j + 1] + w2 * uv[j + 2]);
                    }
                    if !m.corner_colors.is_empty() {
                        let co = &m.corner_colors[j..];
                        mesh.corner_colors.push(std::array::from_fn(|i| {
                            w0 as f32 * co[0][i] + w1 as f32 * co[1][i] + w2 as f32 * co[2][i]
                        }));
                    }
                    let normal = if m.corner_normals.is_empty() {
                        n
                    } else {
                        let ns = &m.corner_normals[j..];
                        w0 * ns[0] + w1 * ns[1] + w2 * ns[2]
                    };
                    mesh.corner_normals.push(
                        if cut { -1. } else { 1. }
                            * normal.try_normalize().unwrap_or_else(|| n.normalize()),
                    );
                }
            }
        }
        if sources.len() != gl.num_tri() {
            return Err(unmapped());
        }
        if !mesh.indices.is_empty()
            && (!mesh.check_manifold_stats()?.is_closed_manifold() || mesh.signed_volume()? <= 0.)
        {
            return Err(error(
                Code::CsgBackendFailure,
                format!(
                    "invalid CSG result topology {:?}, V={}, vol={}, merges={}",
                    mesh.check_manifold_stats()?,
                    mesh.positions.len(),
                    mesh.signed_volume()?,
                    gl.merge_from_vert.len()
                ),
            ));
        }
        cancel.check()?;
        Ok(CsgResult {
            mesh,
            provenance,
            sources,
        })
    }
}

pub(crate) fn compact_positions(
    positions: &[DVec3],
    used: impl Iterator<Item = u32>,
) -> (Vec<DVec3>, Vec<u32>) {
    let mut ids = vec![u32::MAX; positions.len()];
    for i in used {
        ids[i as usize] = 0;
    }
    let mut out = Vec::new();
    for (i, id) in ids.iter_mut().enumerate() {
        if *id == 0 {
            *id = out.len() as u32;
            out.push(positions[i]);
        }
    }
    (out, ids)
}

pub(crate) fn compact_triangles(
    m: &TriMesh,
    positions: &[DVec3],
    faces: &[(usize, [u32; 3])],
) -> Result<TriMesh> {
    let mut out = TriMesh {
        chunk_size: m.chunk_size,
        ..Default::default()
    };
    let (vertices, ids) = compact_positions(positions, faces.iter().flat_map(|(_, tri)| *tri));
    out.positions = vertices;
    for &(fi, tri) in faces {
        out.indices.push(tri.map(|v| ids[v as usize]));
        if let Some(&v) = m.face_provenance.get(fi) {
            out.face_provenance.push(v);
        }
        if let Some(v) = m.face_materials.get(fi) {
            out.face_materials.push(v.clone());
        }
        if let Some(v) = m.face_groups.get(fi) {
            out.face_groups.push(v.clone());
        }
        if let Some(&v) = m.is_original_edge.get(fi) {
            out.is_original_edge.push(v);
        }
        if let Some(&v) = m.sources.get(fi) {
            out.sources.push(v);
        }
        let r = 3 * fi..3 * fi + 3;
        if !m.corner_normals.is_empty() {
            out.corner_normals
                .extend_from_slice(&m.corner_normals[r.clone()]);
        }
        if !m.corner_colors.is_empty() {
            out.corner_colors
                .extend_from_slice(&m.corner_colors[r.clone()]);
        }
        for (channel, values) in &m.corner_uvs {
            out.corner_uvs
                .entry(channel.clone())
                .or_default()
                .extend_from_slice(&values[r.clone()]);
        }
    }
    out.validate()?;
    Ok(out)
}
pub(crate) fn degenerate([a, b, c]: [DVec3; 3], tolerance: f64) -> bool {
    let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
    (b - a).cross(c - a).length() <= tolerance * longest
}

pub fn auto_heal(m: &TriMesh, max_weld_dist: f64) -> Result<(TriMesh, WeldStats)> {
    m.validate()?;
    let mut corner = vec![None; m.positions.len()];
    let mut boundary = BTreeSet::new();
    let compatible = |a: usize, b: usize| {
        m.face_materials.get(a / 3) == m.face_materials.get(b / 3)
            && m.corner_uvs.values().all(|uv| uv[a] == uv[b])
    };
    for (i, &id) in m.indices.iter().flatten().enumerate() {
        if let Some(prev) = corner[id as usize].replace(i)
            && !compatible(prev, i)
        {
            boundary.insert(id);
        }
    }
    let (ids, mut stats) = crate::smooth_edit::representatives(
        &m.positions,
        max_weld_dist,
        |id| corner[id as usize].is_some() && !boundary.contains(&id),
        |a, b| compatible(corner[a as usize].unwrap(), corner[b as usize].unwrap()),
    )?;
    let tol = polykeel_core::Tolerance::default().at(m.compute_aabb().map_or(0., |b| b.diagonal()));
    let mut faces = vec![];
    for (i, tri) in m.indices.iter().enumerate() {
        let t = tri.map(|v| ids[v as usize]);
        if degenerate(t.map(|v| m.positions[v as usize]), tol) {
            stats.removed_faces += 1;
        } else {
            faces.push((i, t));
        }
    }
    let out = compact_triangles(m, &m.positions, &faces)?;
    stats.removed_unused = m.positions.len() - stats.merged_vertices - out.positions.len();
    let s = out.check_manifold_stats()?;
    if s.non_manifold_edges + s.non_manifold_vertices + s.inconsistent_winding > 0 {
        return Err(error(
            Code::NonManifold,
            "repair would leave a non-manifold surface",
        ));
    }
    Ok((out, stats))
}
