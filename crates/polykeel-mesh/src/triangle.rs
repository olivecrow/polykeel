use crate::{ProvenanceId, Result, edge_key};
use polykeel_core::{
    Aabb3, ContentHash, DVec2, DVec3, DiagnosticCode, FaceGroupId, MaterialSlotId,
    PolykeelError::{self, InvalidGeometry},
    Tolerance, Transform3, hash_f64_canonical,
};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriangleSource {
    pub face: u32,
    pub corners: [u32; 3],
}

/// Optional streams are empty or dense. Corner offset = 3 * triangle + local corner.
#[derive(Clone, Debug, PartialEq)]
pub struct TriMesh {
    pub positions: Vec<DVec3>,
    pub indices: Vec<[u32; 3]>,
    pub face_provenance: Vec<ProvenanceId>,
    pub face_materials: Vec<MaterialSlotId>,
    pub face_groups: Vec<Option<FaceGroupId>>,
    pub corner_normals: Vec<DVec3>,
    pub corner_uvs: BTreeMap<String, Vec<DVec2>>,
    pub corner_colors: Vec<[f32; 4]>,
    /// Entry i describes the edge from corner i to (i + 1) % 3.
    pub is_original_edge: Vec<[bool; 3]>,
    pub sources: Vec<TriangleSource>,
    pub chunk_size: usize,
}

impl Default for TriMesh {
    fn default() -> Self {
        Self {
            positions: vec![],
            indices: vec![],
            face_provenance: vec![],
            face_materials: vec![],
            face_groups: vec![],
            corner_normals: vec![],
            corner_uvs: BTreeMap::new(),
            corner_colors: vec![],
            is_original_edge: vec![],
            sources: vec![],
            chunk_size: 32 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManifoldStats {
    pub triangles: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub non_manifold_vertices: usize,
    pub inconsistent_winding: usize,
    pub degenerate_faces: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifoldDefect {
    Degenerate,
    Boundary((u32, u32)),
    NonManifoldEdge((u32, u32)),
    Winding((u32, u32)),
    PinchedVertex(u32),
}

#[derive(Debug, Default)]
pub struct ManifoldDetail {
    pub edges: usize,
    pub components: usize,
    /// Dense zero-based labels in order of first triangle.
    pub component: Vec<usize>,
    /// Representative incident face and exact defective element.
    pub defects: Vec<(usize, ManifoldDefect)>,
}

impl ManifoldStats {
    pub fn is_closed_manifold(self) -> bool {
        self.triangles > 0
            && self.boundary_edges == 0
            && self.non_manifold_edges == 0
            && self.non_manifold_vertices == 0
            && self.inconsistent_winding == 0
            && self.degenerate_faces == 0
    }
}

fn invalid_index(triangle: usize, vertex: u32) -> PolykeelError {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::InvalidGeometry,
        message: format!("triangle {triangle}: vertex index {vertex} out of bounds"),
    }
}

fn hash_stream(h: &mut blake3::Hasher, bytes: &[u8]) {
    if bytes.len() >= 1024 * 1024 {
        h.update_with_join::<blake3::join::RayonJoin>(bytes);
    } else {
        h.update(bytes);
    }
}

impl TriMesh {
    pub fn validate(&self) -> Result<()> {
        let n = self.indices.len();
        if !(16384..=65536).contains(&self.chunk_size) {
            return Err(InvalidGeometry("chunk size outside 16K..=64K triangles"));
        }
        for (triangle, indices) in self.indices.iter().enumerate() {
            for &i in indices {
                if i as usize >= self.positions.len() {
                    return Err(invalid_index(triangle, i));
                }
            }
        }
        if [
            self.face_provenance.len(),
            self.face_materials.len(),
            self.face_groups.len(),
            self.is_original_edge.len(),
            self.sources.len(),
        ]
        .iter()
        .any(|&len| len != 0 && len != n)
            || [self.corner_normals.len(), self.corner_colors.len()]
                .iter()
                .any(|&len| len != 0 && len != n * 3)
            || self.corner_uvs.values().any(|uv| uv.len() != n * 3)
        {
            return Err(InvalidGeometry("inconsistent mesh stream lengths"));
        }
        if self
            .positions
            .iter()
            .chain(&self.corner_normals)
            .any(|v| !v.is_finite())
            || self.corner_uvs.values().flatten().any(|v| !v.is_finite())
            || self.corner_colors.iter().flatten().any(|c| !c.is_finite())
        {
            return Err(PolykeelError::NonFinite);
        }
        Ok(())
    }

    pub fn compute_aabb(&self) -> Option<Aabb3> {
        Aabb3::from_points(&self.positions)
    }

    fn hash_indices(&self, h: &mut blake3::Hasher) {
        h.update(&(self.positions.len() as u64).to_le_bytes());
        h.update(&(self.indices.len() as u64).to_le_bytes());
        if cfg!(target_endian = "little") {
            hash_stream(h, bytemuck::cast_slice(&self.indices));
        } else {
            for i in self.indices.iter().flatten() {
                h.update(&i.to_le_bytes());
            }
        }
    }

    pub fn topology_hash(&self) -> ContentHash {
        let mut h = blake3::Hasher::new();
        h.update(b"TriMesh/topology/v1");
        self.hash_indices(&mut h);
        ContentHash(h.finalize().into())
    }

    pub fn geometry_hash(&self) -> Result<ContentHash> {
        let mut h = blake3::Hasher::new();
        h.update(b"TriMesh/geometry/v1");
        self.hash_indices(&mut h);
        // Bulk reads preserve the v1 stream on little endian hosts. Signed
        // zero must hash like positive zero; keep the canonical scalar path
        // for exceptional lanes and non-native byte order.
        let values: &[f64] = bytemuck::cast_slice(&self.positions);
        let mut start = 0;
        for (i, &v) in values.iter().enumerate() {
            if cfg!(target_endian = "big") || !v.is_finite() || v.to_bits() == (-0.0f64).to_bits() {
                hash_stream(&mut h, bytemuck::cast_slice(&values[start..i]));
                hash_f64_canonical(&mut h, v)?;
                start = i + 1;
            }
        }
        hash_stream(&mut h, bytemuck::cast_slice(&values[start..]));
        Ok(ContentHash(h.finalize().into()))
    }

    fn points(&self, triangle: usize) -> Result<[DVec3; 3]> {
        let get = |i: u32| {
            self.positions
                .get(i as usize)
                .copied()
                .ok_or_else(|| invalid_index(triangle, i))
        };
        let [a, b, c] = self.indices[triangle];
        Ok([get(a)?, get(b)?, get(c)?])
    }

    /// Closed, oriented shells only. Shift the origin to reduce cancellation.
    pub fn signed_volume(&self) -> Result<f64> {
        let origin = self.positions.first().copied().unwrap_or_default();
        let mut volume = 0.;
        for i in 0..self.indices.len() {
            let [a, b, c] = self.points(i)?;
            volume += (a - origin).dot((b - origin).cross(c - origin));
        }
        if !volume.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        Ok(volume / 6.)
    }

    pub fn surface_area(&self) -> Result<f64> {
        let mut area = 0.;
        for i in 0..self.indices.len() {
            let [a, b, c] = self.points(i)?;
            area += (b - a).cross(c - a).length();
        }
        if !area.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        Ok(area * 0.5)
    }

    pub fn check_manifold_stats(&self) -> Result<ManifoldStats> {
        self.manifold(None)
    }

    pub fn analyze_manifold(&self) -> Result<(ManifoldStats, ManifoldDetail)> {
        let mut detail = ManifoldDetail::default();
        let stats = self.manifold(Some(&mut detail))?;
        Ok((stats, detail))
    }

    fn manifold(&self, mut detail: Option<&mut ManifoldDetail>) -> Result<ManifoldStats> {
        // Each corner begins in its own fan. Join the two endpoint pairs at a shared
        // edge, so two otherwise closed shells pinched at a vertex are detected.
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        let mut stats = ManifoldStats {
            triangles: self.indices.len(),
            ..Default::default()
        };
        let mut parent: Vec<_> = (0..3 * self.indices.len()).collect();
        if let Some(d) = detail.as_deref_mut() {
            d.component = (0..self.indices.len()).collect();
        }
        let mut edges = HashMap::new();
        let tolerance = Tolerance::default().at(self.compute_aabb().map_or(0., Aabb3::diagonal));
        for (face, &tri) in self.indices.iter().enumerate() {
            let [a, b, c] = self.points(face)?;
            let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
            let area2 = (b - a).cross(c - a).length();
            if !area2.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            if area2 <= longest * tolerance {
                stats.degenerate_faces += 1;
                if let Some(d) = detail.as_deref_mut() {
                    d.defects.push((face, ManifoldDefect::Degenerate));
                }
            }
            for i in 0..3 {
                let j = (i + 1) % 3;
                let (u, v) = (tri[i], tri[j]);
                let mut pair = [3 * face + i, 3 * face + j];
                if u > v {
                    pair.swap(0, 1);
                }
                let (first, counts) = edges.entry(edge_key(u, v)).or_insert((pair, [0usize; 2]));
                if *first != pair {
                    if let Some(d) = detail.as_deref_mut() {
                        let from = root(&mut d.component, face);
                        let to = root(&mut d.component, first[0] / 3);
                        d.component[from] = to;
                    }
                    for k in 0..2 {
                        let from = root(&mut parent, pair[k]);
                        parent[from] = root(&mut parent, first[k]);
                    }
                }
                counts[usize::from(u > v)] += 1;
            }
        }
        if let Some(d) = detail.as_deref_mut() {
            d.edges = edges.len();
            for i in 0..d.component.len() {
                d.component[i] = root(&mut d.component, i);
            }
            let mut ids = vec![usize::MAX; d.component.len()];
            for label in &mut d.component {
                if ids[*label] == usize::MAX {
                    ids[*label] = d.components;
                    d.components += 1;
                }
                *label = ids[*label];
            }
        }
        for (edge, (pair, [forward, backward])) in edges {
            let kind = match forward + backward {
                1 => {
                    stats.boundary_edges += 1;
                    ManifoldDefect::Boundary(edge)
                }
                2 if forward != backward => {
                    stats.inconsistent_winding += 1;
                    ManifoldDefect::Winding(edge)
                }
                2 => continue,
                _ => {
                    stats.non_manifold_edges += 1;
                    ManifoldDefect::NonManifoldEdge(edge)
                }
            };
            if let Some(d) = detail.as_deref_mut() {
                d.defects.push((pair[0] / 3, kind));
            }
        }
        let mut fans = vec![0u8; self.positions.len()];
        for (i, p) in parent.into_iter().enumerate() {
            if i == p {
                let vertex = self.indices[i / 3][i % 3] as usize;
                if fans[vertex] == 1
                    && let Some(d) = detail.as_deref_mut()
                {
                    d.defects
                        .push((i / 3, ManifoldDefect::PinchedVertex(vertex as u32)));
                }
                fans[vertex] = fans[vertex].saturating_add(1);
            }
        }
        if let Some(d) = detail {
            d.defects.sort_unstable_by_key(|&(face, kind)| {
                let (tag, a, b) = match kind {
                    ManifoldDefect::Degenerate => (0, 0, 0),
                    ManifoldDefect::Boundary((a, b)) => (1, a, b),
                    ManifoldDefect::NonManifoldEdge((a, b)) => (2, a, b),
                    ManifoldDefect::Winding((a, b)) => (3, a, b),
                    ManifoldDefect::PinchedVertex(a) => (4, a, a),
                };
                (face, tag, a, b)
            });
        }
        stats.non_manifold_vertices = fans.into_iter().filter(|&count| count > 1).count();
        Ok(stats)
    }

    /// Both inputs must refer to the same provenance table. Reject partial streams
    /// before modifying either mesh, especially unmatched external UV channels.
    pub fn append(&mut self, other: &Self) -> Result<()> {
        self.validate()?;
        other.validate()?;
        let offset = self.positions.len();
        if offset + other.positions.len() > u32::MAX as usize {
            return Err(InvalidGeometry("vertex count exceeds u32"));
        }
        if !self.indices.is_empty() && !other.indices.is_empty() {
            let streams = |mesh: &Self| {
                [
                    mesh.face_provenance.is_empty(),
                    mesh.face_materials.is_empty(),
                    mesh.face_groups.is_empty(),
                    mesh.corner_normals.is_empty(),
                    mesh.corner_colors.is_empty(),
                    mesh.is_original_edge.is_empty(),
                    mesh.sources.is_empty(),
                ]
            };
            if streams(self) != streams(other)
                || !self.corner_uvs.keys().eq(other.corner_uvs.keys())
            {
                return Err(InvalidGeometry("incompatible mesh streams"));
            }
        }
        let face_offset = self
            .sources
            .iter()
            .map(|s| u64::from(s.face) + 1)
            .max()
            .unwrap_or(0);
        if other
            .sources
            .iter()
            .any(|s| face_offset + u64::from(s.face) > u64::from(u32::MAX))
        {
            return Err(InvalidGeometry("source face count exceeds u32"));
        }
        if self.indices.is_empty() {
            self.corner_uvs.clear();
        }
        self.positions.extend_from_slice(&other.positions);
        if other.indices.is_empty() {
            return Ok(());
        }
        self.indices.extend(
            other
                .indices
                .iter()
                .map(|tri| tri.map(|v| v + offset as u32)),
        );
        self.face_provenance
            .extend_from_slice(&other.face_provenance);
        self.face_materials.extend_from_slice(&other.face_materials);
        self.face_groups.extend_from_slice(&other.face_groups);
        self.corner_normals.extend_from_slice(&other.corner_normals);
        self.corner_colors.extend_from_slice(&other.corner_colors);
        self.is_original_edge
            .extend_from_slice(&other.is_original_edge);
        self.sources
            .extend(other.sources.iter().map(|s| TriangleSource {
                face: s.face + face_offset as u32,
                ..*s
            }));
        for (name, channel) in &other.corner_uvs {
            self.corner_uvs
                .entry(name.clone())
                .or_default()
                .extend_from_slice(channel);
        }
        Ok(())
    }

    /// Reverse all corner streams together after a reflected placement.
    /// Normals have already been transformed by the inverse transpose.
    pub fn reverse_order(&mut self) {
        for tri in &mut self.indices {
            tri.swap(1, 2);
        }
        for source in &mut self.sources {
            source.corners.swap(1, 2);
        }
        for edges in &mut self.is_original_edge {
            edges.swap(0, 2);
        }
        for tri in self.corner_normals.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        for tri in self.corner_colors.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        for tri in self
            .corner_uvs
            .values_mut()
            .flat_map(|channel| channel.chunks_exact_mut(3))
        {
            tri.swap(1, 2);
        }
    }

    pub fn flip_winding(&mut self) {
        self.reverse_order();
        for n in &mut self.corner_normals {
            *n = -*n;
        }
    }

    pub fn transformed(&self, transform: Transform3) -> Result<Self> {
        let matrix = transform.matrix()?;
        let mut result = self.clone();
        for p in &mut result.positions {
            *p = matrix.transform_point3(*p);
        }
        for (i, n) in result.corner_normals.iter_mut().enumerate() {
            *n = (transform.rotation * (*n / transform.scale))
                .try_normalize()
                .ok_or_else(|| PolykeelError::Diagnostic {
                    code: DiagnosticCode::InvalidGeometry,
                    message: format!(
                        "triangle {}, corner {}: invalid transformed normal",
                        i / 3,
                        i % 3
                    ),
                })?;
        }
        let [x, y, z] = transform.scale.to_array();
        if (x < 0.) ^ (y < 0.) ^ (z < 0.) {
            result.reverse_order();
        }
        result.validate()?;
        Ok(result)
    }
}
