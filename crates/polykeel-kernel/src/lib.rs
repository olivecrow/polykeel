//! Local-space geometry operations. Generator provenance IDs index the table
//! returned with the mesh. Topology-preserving modifiers reuse that table.
use glam::{DVec2, DVec3};
use polykeel_core::{
    DiagnosticCode as Code, FaceGroupId, FeatureId, MaterialSlotId, PartId, PolykeelError,
    PolykeelError::InvalidGeometry as Invalid,
};
use polykeel_mesh::{
    CornerAttr, MappingQuality, MappingShape, PolyFace, PolyMesh, ProvenanceRecord,
    ProvenanceTable, TriMesh,
};
use std::collections::BTreeMap;

mod bevel;
mod cleanup;
pub mod curves;
mod deform;
mod edit;
mod local_subdivision;
pub mod modifiers_hard;
pub mod primitives;
pub mod profile_ops;
mod qem;
pub mod smooth_edit;
mod subdivision;
mod topology;
pub mod uv_and_lod;
pub use cleanup::{CleanupOptions, CleanupStats, cleanup, dissolve_edge};
pub use curves::*;
pub use deform::{AxisDeform, deform_axis, project_vertices};
pub use edit::{
    apply_local_edits, apply_tracked_edits, indexed_faces, indexed_geometry, set_face_tag,
};
pub use modifiers_hard::*;
pub use primitives::*;
pub use profile_ops::*;
pub use smooth_edit::*;
pub use topology::{
    Bisect, LoopCut, bisect, bisect_compat, bridge_loops, bridge_loops_compat, loop_cut,
};
pub use uv_and_lod::*;

pub type Result<T> = std::result::Result<T, PolykeelError>;
pub type RoleTags = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, Default)]
pub struct Generated {
    pub mesh: PolyMesh,
    pub provenance: ProvenanceTable,
    /// Exceptional vertices with their own roles, such as lathe poles.
    pub vertex_provenance: BTreeMap<u32, polykeel_mesh::ProvenanceId>,
}
impl std::ops::Deref for Generated {
    type Target = PolyMesh;
    fn deref(&self) -> &PolyMesh {
        &self.mesh
    }
}
impl polykeel_mesh::PolygonSource for Generated {
    fn polygons(&self) -> &PolyMesh {
        &self.mesh
    }
}
impl std::ops::DerefMut for Generated {
    fn deref_mut(&mut self) -> &mut PolyMesh {
        &mut self.mesh
    }
}
fn error(code: Code, message: impl Into<String>) -> PolykeelError {
    PolykeelError::Diagnostic {
        code,
        message: message.into(),
    }
}
fn unit(v: DVec3) -> Result<DVec3> {
    v.try_normalize()
        .ok_or(Invalid("zero or invalid direction"))
}
fn positive(lengths: &[f64]) -> Result<()> {
    if lengths.iter().any(|x| !x.is_finite() || *x < 1e-5) {
        Err(Invalid("invalid length"))
    } else {
        Ok(())
    }
}
fn segments(n: usize, min: usize) -> Result<()> {
    if n > 4096 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "more than 4096 segments",
        ));
    }
    if n < min {
        return Err(Invalid("too few segments"));
    }
    Ok(())
}
fn budget(n: usize, m: usize) -> Result<()> {
    if n.saturating_mul(m) > 4_000_000 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "mesh exceeds four million elements",
        ));
    }
    Ok(())
}
fn editable(m: &PolyMesh) -> Result<()> {
    if !m.external_uvs.is_empty() {
        return Err(error(
            Code::UvRebindRequired,
            "topology edits require external UV rebinding",
        ));
    }
    Ok(())
}
fn normal(v: &[DVec3], face: &[u32]) -> Result<DVec3> {
    unit(polykeel_mesh::area_vector(face, |i| v[i as usize]))
}
/// Bake an affine node into a copy. Edge keys and provenance use vertex IDs,
/// which stay fixed even when a reflection reverses each polygon loop.
pub fn transform(input: &Generated, trs: polykeel_core::Transform3) -> Result<Generated> {
    let mat = trs.matrix()?;
    let normal = mat.inverse().transpose();
    let reflect = mat.determinant() < 0.;
    let mut out = input.clone();
    let mesh = &mut out.mesh;
    for p in &mut mesh.vertices {
        *p = mat.transform_point3(*p);
    }
    let mut start = 0;
    for face in &mut mesh.faces {
        for corner in &mut face.corners {
            if let Some(n) = &mut corner.normal {
                *n = unit(normal.transform_vector3(*n))?;
            }
        }
        if reflect {
            reverse(face);
            let end = start + face.vertices.len();
            for stream in mesh.external_uvs.values_mut() {
                stream
                    .corner_indices
                    .get_mut(start..end)
                    .ok_or(Invalid("missing UV corner"))?
                    .reverse();
            }
            start = end;
        }
    }
    if reflect && !mesh.external_uvs.is_empty() {
        let topology = mesh.topology_hash();
        let mapping = mesh.corner_mapping_hash();
        for stream in mesh.external_uvs.values_mut() {
            stream.topology_hash = topology;
            stream.corner_mapping_hash = mapping;
        }
    }
    for pose in mesh.anchors.values_mut() {
        pose.position = mat.transform_point3(pose.position);
        if let Some(axis) = &mut pose.axis {
            *axis = unit(mat.transform_vector3(*axis))?;
        }
        if let Some(q) = &mut pose.frame {
            let y = unit(mat.transform_vector3(*q * DVec3::Y))?;
            let x = unit(y.cross(mat.transform_vector3(*q * DVec3::Z)))?;
            *q = glam::DQuat::from_mat3(&glam::DMat3::from_cols(x, y, x.cross(y))).normalize();
        }
    }
    Ok(out)
}

fn reverse(f: &mut PolyFace) {
    f.vertices.reverse();
    f.corners.reverse();
}
fn record(op: &str, role: &str, tags: Vec<String>) -> Result<ProvenanceRecord> {
    Ok(ProvenanceRecord {
        owner: PartId::new(op)?,
        origin: FeatureId::new(format!("{op}.{role}"))?,
        operation: op.into(),
        role: role.into(),
        tags,
        mapping_quality: MappingQuality::Exact,
        mapping_shape: MappingShape::OneToOne,
    })
}
impl Generated {
    /// Bind a composed generator to its public operation, retaining its roles.
    fn named(mut self, name: &str) -> Result<Self> {
        let mut table = ProvenanceTable::default();
        let mut remap = Vec::with_capacity(self.provenance.len());
        for r in self.provenance.records() {
            remap.push(table.intern(record(name, &r.role, r.tags.clone())?)?);
        }
        for f in &mut self.mesh.faces {
            f.provenance = remap[f.provenance.0 as usize];
        }
        for id in self.vertex_provenance.values_mut() {
            *id = remap[id.0 as usize];
        }
        self.provenance = table;
        Ok(self)
    }
    fn template(&mut self, op: &str, role: &str, tags: &RoleTags) -> Result<PolyFace> {
        Ok(PolyFace {
            vertices: vec![],
            corners: vec![],
            material_slot: MaterialSlotId::new("default")?,
            face_group: Some(FaceGroupId::new(role)?),
            provenance: self.provenance.intern(record(
                op,
                role,
                tags.get(role).cloned().unwrap_or_default(),
            )?)?,
        })
    }
    fn face(&mut self, template: &PolyFace, vertices: impl Into<Vec<u32>>) {
        self.mesh.faces.push(PolyFace {
            vertices: vertices.into(),
            ..template.clone()
        });
    }
    fn point(&mut self, v: DVec3) -> u32 {
        let i = self.vertices.len() as u32;
        self.mesh.vertices.push(v);
        i
    }
}

fn subset(f: &PolyFace, order: &[usize]) -> PolyFace {
    PolyFace {
        vertices: order.iter().map(|&i| f.vertices[i]).collect(),
        corners: order
            .iter()
            .filter_map(|&i| f.corners.get(i).cloned())
            .collect(),
        material_slot: f.material_slot.clone(),
        face_group: f.face_group.clone(),
        provenance: f.provenance,
    }
}

/// Copy external values into derived, face-varying corners on a private mesh.
/// An external stream may never be indexed with a different topology.
fn derive_corners(m: &mut PolyMesh) -> Result<()> {
    if m.external_uvs.is_empty() {
        return Ok(());
    }
    let topology = m.topology_hash();
    let mapping = m.corner_mapping_hash();
    let count: usize = m.faces.iter().map(|f| f.vertices.len()).sum();
    for (name, s) in std::mem::take(&mut m.external_uvs) {
        let bad = || error(Code::UvRebindRequired, name.clone());
        if s.topology_hash != topology
            || s.corner_mapping_hash != mapping
            || s.corner_indices.len() != count
        {
            return Err(bad());
        }
        let mut k = 0;
        for f in &mut m.faces {
            f.corners.resize_with(f.vertices.len(), CornerAttr::default);
            for corner in &mut f.corners {
                let uv = *s.values.get(s.corner_indices[k] as usize).ok_or_else(bad)?;
                if !uv.is_finite() || corner.uvs.insert(name.clone(), uv).is_some() {
                    return Err(bad());
                }
                k += 1;
            }
        }
    }
    Ok(())
}

fn warped(points: &[DVec3], face: &PolyFace) -> bool {
    if let [a, b, c, d] = face.vertices[..] {
        let [p, q, r, s] = [a, b, c, d].map(|i| points[i as usize]);
        // A split edge may put the first three corners on the same line.
        // Normalizing their roundoff would classify a planar transition as
        // warped and force a zero-area triangle. Use the larger base instead.
        let first = (q - p).cross(r - p);
        let second = (r - p).cross(s - p);
        let (base, opposite) = if first.length_squared() >= second.length_squared() {
            (first, s - p)
        } else {
            (second, q - p)
        };
        return base.dot(opposite).abs() > 1e-8 * base.length();
    }
    false
}

/// Tessellate warped subdivision/loft quads without modifying the control net.
/// The mesh crate deliberately rejects non-planar control polygons.
pub fn surface_trimesh(mesh: &PolyMesh) -> Result<TriMesh> {
    mesh.check_indices()?;
    if !mesh.faces.iter().any(|f| warped(&mesh.vertices, f)) {
        return mesh.to_trimesh();
    }
    let mut derived;
    let mesh = if mesh.external_uvs.is_empty() {
        mesh
    } else {
        derived = mesh.clone();
        derive_corners(&mut derived)?;
        &derived
    };
    let mut tmp = PolyMesh {
        vertices: mesh.vertices.clone(),
        ..Default::default()
    };
    let mut source = vec![];
    for (i, f) in mesh.faces.iter().enumerate() {
        if warped(&mesh.vertices, f) {
            for order in [[0, 1, 2], [0, 2, 3]] {
                tmp.faces.push(subset(f, &order));
                source.push((i, Some(order)));
            }
        } else {
            tmp.faces.push(f.clone());
            source.push((i, None));
        }
    }
    let mut tri = tmp.to_trimesh()?;
    for (s, edges) in tri.sources.iter_mut().zip(&mut tri.is_original_edge) {
        let (i, order) = source[s.face as usize];
        s.face = i as u32;
        if let Some(order) = order {
            s.corners = s.corners.map(|j| order[j as usize] as u32);
            *edges = std::array::from_fn(|k| (s.corners[k] + 1) % 4 == s.corners[(k + 1) % 3]);
        }
    }
    Ok(tri)
}
