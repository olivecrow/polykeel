use crate::{
    Edge, ProvenanceId, Result, TriMesh, TriangleSource, edge_key,
    profile::{check_ring, signed_area},
};
use polykeel_core::{
    Aabb3, AnchorId, ContentHash, DQuat, DVec2, DVec3, DiagnosticCode, FaceGroupId, MaterialSlotId,
    PartId,
    PolykeelError::{self, InvalidGeometry},
    Tolerance,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CornerAttr {
    pub normal: Option<DVec3>,
    pub uvs: BTreeMap<String, DVec2>,
    pub color: Option<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PolyFace {
    pub vertices: Vec<u32>,
    pub corners: Vec<CornerAttr>,
    pub material_slot: MaterialSlotId,
    pub face_group: Option<FaceGroupId>,
    pub provenance: ProvenanceId,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnchorPose {
    pub position: DVec3,
    pub axis: Option<DVec3>,
    pub frame: Option<DQuat>,
}

/// Original values and their indices in polygon face/corner order.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalUvStream {
    pub part: PartId,
    pub variant: String,
    pub topology_hash: ContentHash,
    pub corner_mapping_hash: ContentHash,
    pub values: Vec<DVec2>,
    pub corner_indices: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolyMesh {
    pub vertices: Vec<DVec3>,
    pub faces: Vec<PolyFace>,
    /// Edges with no incident face. Surface half-edges never include wires.
    pub loose_edges: BTreeSet<Edge>,
    pub edge_creases: BTreeMap<Edge, f64>,
    pub hard_edges: BTreeSet<Edge>,
    pub uv_seams: BTreeSet<Edge>,
    pub anchors: BTreeMap<AnchorId, AnchorPose>,
    pub external_uvs: BTreeMap<String, ExternalUvStream>,
}

#[derive(Clone, Debug)]
pub struct HalfEdge {
    pub vertex: u32,
    pub face: usize,
    pub corner: usize,
    pub next: usize,
    pub twin: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Adjacency {
    pub half_edges: Vec<HalfEdge>,
    pub incidence: BTreeMap<Edge, Vec<usize>>,
}

fn at_face(index: usize) -> impl Fn(PolykeelError) -> PolykeelError {
    move |err| {
        let (code, message) = match err {
            InvalidGeometry(reason) => (DiagnosticCode::InvalidGeometry, reason.to_owned()),
            PolykeelError::Diagnostic { code, message } => (code, message),
            other => return other,
        };
        PolykeelError::Diagnostic {
            code,
            message: format!("face {index}: {message}"),
        }
    }
}

/// Twice the oriented area, evaluated relative to a local origin.
pub fn area_vector(ids: &[u32], point: impl Fn(u32) -> DVec3) -> DVec3 {
    let Some(&v) = ids.first() else {
        return DVec3::ZERO;
    };
    let origin = point(v);
    ids[1..]
        .windows(2)
        .map(|p| (point(p[0]) - origin).cross(point(p[1]) - origin))
        .sum()
}

impl PolyFace {
    pub fn check_indices(&self, vertex_count: usize) -> Result<()> {
        if self.vertices.len() < 3 || self.vertices.iter().any(|&v| v as usize >= vertex_count) {
            return Err(InvalidGeometry("invalid polygon indices"));
        }
        if !self.corners.is_empty() && self.corners.len() != self.vertices.len() {
            return Err(InvalidGeometry("polygon corner count mismatch"));
        }
        Ok(())
    }

    // The area vector is twice the oriented area. Subtract a local origin for precision.
    fn area_vector(&self, points: &[DVec3]) -> Result<DVec3> {
        let sum = area_vector(&self.vertices, |v| points[v as usize]);
        if !sum.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        if sum.length_squared() == 0. {
            return Err(InvalidGeometry(if self.vertices.len() == 3 {
                "degenerate triangle (area 0 m^2)"
            } else {
                "degenerate polygon (area 0 m^2)"
            }));
        }
        Ok(sum)
    }
}

impl PolyMesh {
    /// Validate connectivity without allocating a half-edge graph.
    pub fn check_indices(&self) -> Result<()> {
        for (i, f) in self.faces.iter().enumerate() {
            f.check_indices(self.vertices.len()).map_err(at_face(i))?;
        }
        if self
            .loose_edges
            .iter()
            .any(|&(a, b)| a >= b || b as usize >= self.vertices.len())
        {
            return Err(InvalidGeometry("invalid loose edge"));
        }
        Ok(())
    }

    /// Rebuild on demand, so public vertex and face edits cannot leave stale twins.
    pub fn adjacency(&self) -> Result<Adjacency> {
        let mut result = Adjacency::default();
        let edges = &mut result.half_edges;
        for (face, polygon) in self.faces.iter().enumerate() {
            polygon
                .check_indices(self.vertices.len())
                .map_err(at_face(face))?;
            let base = edges.len();
            for (corner, &vertex) in polygon.vertices.iter().enumerate() {
                let next = (corner + 1) % polygon.vertices.len();
                let key = edge_key(vertex, polygon.vertices[next]);
                result.incidence.entry(key).or_default().push(edges.len());
                edges.push(HalfEdge {
                    vertex,
                    face,
                    corner,
                    next: base + next,
                    twin: None,
                });
            }
        }
        for incident in result.incidence.values() {
            if let &[a, b] = incident.as_slice()
                && edges[a].vertex != edges[b].vertex
            {
                edges[a].twin = Some(b);
                edges[b].twin = Some(a);
            }
        }
        Ok(result)
    }

    pub fn compute_vertex_normals(&mut self) -> Result<()> {
        self.smooth_normals(false, None)
    }

    pub fn compute_weighted_normals(&mut self) -> Result<()> {
        self.smooth_normals(true, None)
    }

    /// Same topology, new positions. Recompute only affected fans with
    /// explicit normals. Keep flat corners implicit and respect split normals
    /// even when an earlier smoothing pass left no permanent hard edge.
    pub fn refresh_moved_normals(&mut self, previous: &[DVec3]) -> Result<()> {
        if previous.len() != self.vertices.len() {
            return Err(InvalidGeometry("previous vertex count mismatch"));
        }
        if self
            .faces
            .iter()
            .flat_map(|f| &f.corners)
            .any(|c| c.normal.is_some())
        {
            self.smooth_normals(false, Some(previous))?;
        }
        Ok(())
    }

    fn smooth_normals(&mut self, weighted: bool, previous: Option<&[DVec3]>) -> Result<()> {
        let adjacency = self.adjacency()?;
        let edges = &adjacency.half_edges;
        let areas = self
            .faces
            .iter()
            .enumerate()
            .map(|(i, f)| f.area_vector(&self.vertices).map_err(at_face(i)))
            .collect::<Result<Vec<_>>>()?;
        let changed = previous.map(|old| {
            self.faces
                .iter()
                .map(|f| {
                    f.vertices.iter().any(|&v| {
                        let i = v as usize;
                        self.vertices[i] != old[i]
                    })
                })
                .collect::<Vec<_>>()
        });
        let authored = |e: &HalfEdge| {
            self.faces[e.face]
                .corners
                .get(e.corner)
                .and_then(|c| c.normal)
        };
        let mut neighbors = vec![[None; 2]; edges.len()];
        let mut contributions = Vec::with_capacity(edges.len());
        for (i, e) in edges.iter().enumerate() {
            let next = edges[e.next].vertex;
            if let Some(twin) = e.twin
                && !self.hard_edges.contains(&edge_key(e.vertex, next))
            {
                let other = edges[twin].next;
                if previous.is_none() || authored(e) == authored(&edges[other]) {
                    neighbors[i][0] = Some(other);
                    neighbors[other][1] = Some(i);
                }
            }
            let v = &self.faces[e.face].vertices;
            let prev = v[(e.corner + v.len() - 1) % v.len()];
            let p = self.vertices[e.vertex as usize];
            let a = self.vertices[next as usize] - p;
            let b = self.vertices[prev as usize] - p;
            let area = areas[e.face];
            let cross = a.cross(b);
            let mut angle = cross.length().atan2(a.dot(b));
            if cross.dot(area) < 0. {
                angle = std::f64::consts::TAU - angle;
            }
            contributions.push(if weighted {
                area * angle
            } else {
                area.normalize() * angle
            });
        }
        if previous.is_none() {
            for face in &mut self.faces {
                face.corners
                    .resize_with(face.vertices.len(), CornerAttr::default);
            }
        }
        let mut visited = vec![false; edges.len()];
        let mut fan = vec![];
        for start in 0..edges.len() {
            if visited[start] {
                continue;
            }
            fan.clear();
            fan.push(start);
            visited[start] = true;
            let mut sum = DVec3::ZERO;
            let mut pos = 0;
            while pos < fan.len() {
                let i = fan[pos];
                sum += contributions[i];
                for &j in neighbors[i].iter().flatten() {
                    if !visited[j] {
                        visited[j] = true;
                        fan.push(j);
                    }
                }
                pos += 1;
            }
            if let Some(changed) = &changed {
                let e = &edges[start];
                if self.faces[e.face]
                    .corners
                    .get(e.corner)
                    .is_none_or(|c| c.normal.is_none())
                    || !fan.iter().any(|&i| changed[edges[i].face])
                {
                    continue;
                }
            }
            let normal = sum.try_normalize();
            for &i in &fan {
                let e = &edges[i];
                self.faces[e.face].corners[e.corner].normal =
                    Some(normal.unwrap_or_else(|| areas[e.face].normalize()));
            }
        }
        Ok(())
    }

    /// Hash source connectivity separately from the triangle layout.
    pub fn topology_hash(&self) -> ContentHash {
        let mut h = blake3::Hasher::new();
        h.update(b"PolyMesh/topology/v1");
        h.update(&(self.vertices.len() as u64).to_le_bytes());
        for face in &self.faces {
            h.update(&(face.vertices.len() as u64).to_le_bytes());
            for vertex in &face.vertices {
                h.update(&vertex.to_le_bytes());
            }
        }
        if !self.loose_edges.is_empty() {
            h.update(b"/loose_edges");
            for &(a, b) in &self.loose_edges {
                h.update(&a.to_le_bytes());
                h.update(&b.to_le_bytes());
            }
        }
        ContentHash(h.finalize().into())
    }

    /// Identity transfer of the source polygon loops, before any triangulation.
    pub fn corner_mapping_hash(&self) -> ContentHash {
        let mut h = blake3::Hasher::new();
        h.update(b"PolyMesh/corners/v1");
        for (i, face) in self.faces.iter().enumerate() {
            for (j, v) in face.vertices.iter().enumerate() {
                h.update(&(i as u64).to_le_bytes());
                h.update(&(j as u64).to_le_bytes());
                h.update(&v.to_le_bytes());
            }
        }
        ContentHash(h.finalize().into())
    }

    fn check_external_uvs(&self) -> Result<()> {
        if self.external_uvs.is_empty() {
            return Ok(());
        }
        let topology = self.topology_hash();
        let mapping = self.corner_mapping_hash();
        let count = self.faces.iter().map(|f| f.vertices.len()).sum::<usize>();
        for (channel, uv) in &self.external_uvs {
            if uv.topology_hash != topology
                || uv.corner_mapping_hash != mapping
                || uv.corner_indices.len() != count
                || uv
                    .corner_indices
                    .iter()
                    .any(|&i| i as usize >= uv.values.len())
                || uv.values.iter().any(|v| !v.is_finite())
            {
                return Err(PolykeelError::Diagnostic {
                    code: DiagnosticCode::UvRebindRequired,
                    message: channel.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn to_trimesh(&self) -> Result<TriMesh> {
        if !self.loose_edges.is_empty() {
            self.check_indices()?;
        }
        self.check_external_uvs()?;
        let mut mesh = TriMesh {
            positions: self.vertices.clone(),
            ..Default::default()
        };
        let mut channels = BTreeSet::new();
        let mut has_color = false;
        for corner in self.faces.iter().flat_map(|f| &f.corners) {
            channels.extend(corner.uvs.keys());
            has_color |= corner.color.is_some();
        }
        if channels
            .iter()
            .any(|name| self.external_uvs.contains_key(*name))
        {
            return Err(InvalidGeometry("external and authored UV channels overlap"));
        }
        for name in channels.into_iter().chain(self.external_uvs.keys()) {
            mesh.corner_uvs.insert(name.clone(), Vec::new());
        }
        let tolerance =
            Tolerance::default().at(Aabb3::from_points(&self.vertices).map_or(0., Aabb3::diagonal));
        let mut offset = 0;
        let mut triangles = smallvec::SmallVec::<[[usize; 3]; 4]>::new();
        for (face_index, face) in self.faces.iter().enumerate() {
            face.check_indices(self.vertices.len())
                .map_err(at_face(face_index))?;
            let normal = face
                .area_vector(&self.vertices)
                .map_err(at_face(face_index))?
                .normalize();
            let n = face.vertices.len();
            triangulate(
                &self.vertices,
                &face.vertices,
                normal,
                tolerance,
                &mut triangles,
            )
            .map_err(at_face(face_index))?;
            for &corners in &triangles {
                let indices = corners.map(|j| face.vertices[j]);
                validate_triangle(
                    indices.map(|v| self.vertices[v as usize]),
                    tolerance,
                    face_index,
                    mesh.indices.len(),
                )?;
                mesh.indices.push(indices);
                mesh.face_provenance.push(face.provenance);
                mesh.face_materials.push(face.material_slot.clone());
                mesh.face_groups.push(face.face_group.clone());
                mesh.sources.push(TriangleSource {
                    face: face_index as u32,
                    corners: corners.map(|c| c as u32),
                });
                mesh.is_original_edge.push(std::array::from_fn(|k| {
                    (corners[k] + 1) % n == corners[(k + 1) % 3]
                }));
                for j in corners {
                    let attr = face.corners.get(j);
                    mesh.corner_normals
                        .push(attr.and_then(|c| c.normal).unwrap_or(normal));
                    if has_color {
                        mesh.corner_colors
                            .push(attr.and_then(|c| c.color).unwrap_or([1.; 4]));
                    }
                    for (name, dest) in &mut mesh.corner_uvs {
                        let uv = if let Some(stream) = self.external_uvs.get(name) {
                            stream.values[stream.corner_indices[offset + j] as usize]
                        } else {
                            *attr
                                .and_then(|c| c.uvs.get(name))
                                .ok_or(InvalidGeometry("incomplete UV channel"))
                                .map_err(at_face(face_index))?
                        };
                        dest.push(uv);
                    }
                }
            }
            offset += n;
        }
        mesh.validate()?;
        Ok(mesh)
    }
}

/// Identical minimum-height rule for packed triangles, local edits and full
/// polygon publication. Callers choose the extent of the geometry being checked.
pub fn validate_triangle(
    [a, b, c]: [DVec3; 3],
    tolerance: f64,
    face_index: usize,
    triangle: usize,
) -> Result<()> {
    let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
    let area2 = (b - a).cross(c - a).length();
    if !area2.is_finite() || !longest.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if area2 <= tolerance * longest {
        return Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::InvalidGeometry,
            message: format!(
                "face {face_index}, triangle {triangle}: degenerate triangle (minimum height {:.6e} m <= tolerance {tolerance:.6e} m, area {:.6e} m^2)",
                if longest > 0. { area2 / longest } else { 0. },
                area2 * 0.5
            ),
        });
    }
    Ok(())
}

/// Validate a standalone, attribute-free transition quad with the same
/// polygon checks and ear order as export, without materializing its streams.
pub fn validate_quad(points: [DVec3; 4], tolerance: f64) -> Result<()> {
    let ids = [0, 1, 2, 3];
    let normal = area_vector(&ids, |i| points[i as usize])
        .try_normalize()
        .ok_or(InvalidGeometry("degenerate quad"))?;
    let mut triangles = smallvec::SmallVec::new();
    triangulate(&points, &ids, normal, tolerance, &mut triangles)?;
    for (i, corners) in triangles.into_iter().enumerate() {
        validate_triangle(corners.map(|j| points[j]), tolerance, 0, i)?;
    }
    Ok(())
}

fn triangulate(
    points: &[DVec3],
    vertices: &[u32],
    normal: DVec3,
    tol: f64,
    out: &mut smallvec::SmallVec<[[usize; 3]; 4]>,
) -> Result<()> {
    out.clear();
    if vertices.len() == 3 {
        out.push([0, 1, 2]);
        return Ok(());
    }
    let axis = normal.abs().max_position();
    let origin = points[vertices[0] as usize];
    let mut ring = smallvec::SmallVec::<[DVec2; 8]>::with_capacity(vertices.len());
    for &v in vertices {
        let p = points[v as usize] - origin;
        let distance = p.dot(normal).abs();
        if distance > tol {
            return Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::InvalidGeometry,
                message: format!(
                    "non-planar polygon (vertex {v} distance {distance:.6e} m > tolerance {tol:.6e} m)"
                ),
            });
        }
        ring.push(DVec2::new(p[(axis + 1) % 3], p[(axis + 2) % 3]));
    }
    check_ring(&ring, tol)?;
    let sign = signed_area(&ring).signum();
    let side =
        |a: usize, b: usize, p: usize| sign * (ring[b] - ring[a]).perp_dot(ring[p] - ring[a]);
    // A midpoint of an oblique edge may be a few ulps off its line. In the
    // projection, twice the area scales by the dominant normal component.
    // Skip flat ears and keep every boundary point on a proposed diagonal.
    let projected = tol * normal[axis].abs();
    let mut remaining: smallvec::SmallVec<[usize; 8]> = (0..ring.len()).collect();
    // Remaining indices stay sorted, so ties favor the earliest source corner.
    while remaining.len() > 3 {
        let n = remaining.len();
        let mut ear = None;
        for (i, &b) in remaining.iter().enumerate() {
            let a = remaining[(i + n - 1) % n];
            let c = remaining[(i + 1) % n];
            let band = projected * ring[a].distance(ring[c]);
            if side(a, b, c) <= band {
                continue;
            }
            if remaining.iter().any(|&p| {
                p != a
                    && p != b
                    && p != c
                    && side(a, b, p) >= 0.
                    && side(b, c, p) >= 0.
                    && side(c, a, p) >= -band
            }) {
                continue;
            }
            ear = Some((i, [a, b, c]));
            break;
        }
        let (i, tri) = ear.ok_or(InvalidGeometry("no valid ear"))?;
        out.push(tri);
        remaining.remove(i);
    }
    out.push([remaining[0], remaining[1], remaining[2]]);
    Ok(())
}
