//! A revision shares the original SoA streams. Only edited records live in
//! copy-on-write pages. Face/vertex handles never slide when a neighbour dies.
mod edges;
mod index;
mod islands;
mod pages;
mod properties;
mod wires;
pub use properties::FaceRange;
pub use wires::WireEdges;

use crate::{
    CornerAttr, Edge, PolyFace, PolyMesh, ProvenanceId, Result, TriMesh, edge_key, loop_edges,
};
use edges::{EdgeChanges, EdgeTable};
use index::{BlockTree, Incidence, SpatialIndex};
use islands::{Components, Islands};
use pages::Pages;
use polykeel_core::{
    Aabb3, DVec3, DiagnosticCode, FaceGroupId, MaterialSlotId, PolykeelError,
    PolykeelError::InvalidGeometry as Invalid,
};
use properties::FaceSummary;
use smallvec::SmallVec;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

/// The engine can schedule independent index builds on its existing worker
/// pool. Small or one-off consumers can keep all of them lazy.
#[derive(Clone, Copy, Debug)]
pub enum QueryIndex {
    Topology,
    Islands,
    Properties,
    Vertices,
    Faces,
}
impl QueryIndex {
    pub const ALL: [Self; 5] = [
        Self::Faces,
        Self::Topology,
        Self::Vertices,
        Self::Properties,
        Self::Islands,
    ];
}

/// A shared control net can be owned by a higher layer, e.g. a generated part.
pub trait PolygonSource: std::fmt::Debug + Send + Sync {
    fn polygons(&self) -> &PolyMesh;
}

#[derive(Debug)]
enum Source<'a> {
    Borrowed(&'a PolyMesh),
    Shared(Arc<dyn PolygonSource>),
    Triangles(Arc<TriMesh>),
}

#[derive(Debug)]
struct Base<'a> {
    source: Source<'a>,
    default_slot: MaterialSlotId,
    wires: WireEdges,
    components: OnceLock<Arc<Components>>,
    incidence: OnceLock<Incidence>,
    edges: OnceLock<EdgeTable>,
    properties: OnceLock<BlockTree<FaceRange>>,
    vertex_bounds: OnceLock<SpatialIndex>,
    face_bounds: OnceLock<SpatialIndex>,
}

impl Base<'_> {
    fn polygons(&self) -> Option<&PolyMesh> {
        match &self.source {
            Source::Borrowed(m) => Some(m),
            Source::Shared(m) => Some(m.polygons()),
            Source::Triangles(_) => None,
        }
    }

    fn positions(&self) -> &[DVec3] {
        match &self.source {
            Source::Triangles(m) => &m.positions,
            _ => &self.polygons().unwrap().vertices,
        }
    }

    fn face_count(&self) -> usize {
        match &self.source {
            Source::Triangles(m) => m.indices.len(),
            _ => self.polygons().unwrap().faces.len(),
        }
    }

    fn vertices(&self, f: u32) -> &[u32] {
        match &self.source {
            Source::Triangles(m) => &m.indices[f as usize],
            _ => &self.polygons().unwrap().faces[f as usize].vertices,
        }
    }

    fn face(&self, f: u32) -> PolyFace {
        let i = f as usize;
        let Source::Triangles(m) = &self.source else {
            return self.polygons().unwrap().faces[i].clone();
        };
        let mut corners = vec![];
        if !(m.corner_normals.is_empty() && m.corner_colors.is_empty() && m.corner_uvs.is_empty()) {
            for j in 3 * i..3 * i + 3 {
                corners.push(CornerAttr {
                    normal: m.corner_normals.get(j).copied(),
                    color: m.corner_colors.get(j).copied(),
                    uvs: m
                        .corner_uvs
                        .iter()
                        .map(|(name, v)| (name.clone(), v[j]))
                        .collect(),
                });
            }
        }
        // Reserve the common extra corner for an edge split.
        let mut vertices = Vec::with_capacity(4);
        vertices.extend_from_slice(&m.indices[i]);
        PolyFace {
            vertices,
            corners,
            material_slot: m
                .face_materials
                .get(i)
                .unwrap_or(&self.default_slot)
                .clone(),
            face_group: m.face_groups.get(i).cloned().flatten(),
            provenance: m.face_provenance.get(i).copied().unwrap_or(ProvenanceId(0)),
        }
    }
}

/// Cheap read-only metadata for predicates, without allocating polygon loops.
#[derive(Clone, Copy, Debug)]
pub struct FaceInfo<'a> {
    pub material: &'a MaterialSlotId,
    pub group: Option<&'a FaceGroupId>,
    pub provenance: ProvenanceId,
}
impl<'a> From<&'a PolyFace> for FaceInfo<'a> {
    fn from(f: &'a PolyFace) -> Self {
        Self {
            material: &f.material_slot,
            group: f.face_group.as_ref(),
            provenance: f.provenance,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeFlags {
    pub hard: bool,
    pub seam: bool,
    pub crease: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct EditableMesh<'a> {
    base: Arc<Base<'a>>,
    points: Pages<Option<DVec3>, Aabb3>,
    faces: Pages<Option<Arc<PolyFace>>, FaceSummary>,
    touched: Option<Vec<u32>>,
    fans: Pages<SmallVec<[u32; 8]>>,
    wires: WireEdges,
    flags: Arc<BTreeMap<Edge, EdgeFlags>>,
    edge_changes: Arc<OnceLock<EdgeChanges>>,
    islands: Arc<OnceLock<Islands>>,
    next_vertex: u32,
    next_face: u32,
    vertices: usize,
    polygons: usize,
    triangles: usize,
}

impl EditableMesh<'static> {
    pub fn from_triangles(mesh: Arc<TriMesh>) -> Result<Self> {
        mesh.validate()?;
        let tolerance =
            polykeel_core::Tolerance::default().at(mesh.compute_aabb().map_or(0., Aabb3::diagonal));
        let check = |(i, t): (usize, &[u32; 3])| {
            crate::validate_triangle(t.map(|v| mesh.positions[v as usize]), tolerance, i, i)
        };
        if mesh.indices.len() >= 131_072 {
            use rayon::prelude::*;
            // Retain deterministic diagnostics when several triangles are bad.
            if let Some(err) = mesh
                .indices
                .par_iter()
                .enumerate()
                .with_min_len(8192)
                .find_map_first(|item| check(item).err())
            {
                return Err(err);
            }
        } else {
            mesh.indices.iter().enumerate().try_for_each(check)?;
        }
        Self::new(Source::Triangles(mesh))
    }

    pub fn from_shared(source: Arc<dyn PolygonSource>) -> Result<Self> {
        Self::new(Source::Shared(source))
    }
}

impl<'a> EditableMesh<'a> {
    pub fn from_polygons(mesh: &'a PolyMesh) -> Result<Self> {
        Self::new(Source::Borrowed(mesh))
    }

    fn new(source: Source<'a>) -> Result<Self> {
        let mut base = Base {
            wires: WireEdges::default(),
            source,
            default_slot: MaterialSlotId::new("default")?,
            components: OnceLock::new(),
            incidence: OnceLock::new(),
            edges: OnceLock::new(),
            properties: OnceLock::new(),
            vertex_bounds: OnceLock::new(),
            face_bounds: OnceLock::new(),
        };
        base.wires = base
            .polygons()
            .into_iter()
            .flat_map(|m| m.loose_edges.iter().copied())
            .collect();
        let base = Arc::new(base);
        let vertices = base.positions().len();
        let polygons = base.face_count();
        let triangles = if let Some(m) = base.polygons() {
            m.check_indices()?;
            m.faces.iter().map(|f| f.vertices.len() - 2).sum()
        } else {
            polygons
        };
        if vertices >= u32::MAX as usize
            || triangles.saturating_add(2 * polygons) > u32::MAX as usize
        {
            return Err(Invalid("indexed edit exceeds u32 address space"));
        }
        Ok(Self {
            wires: base.wires.clone(),
            base,
            touched: None,
            points: Pages::default(),
            faces: Pages::default(),
            fans: Pages::default(),
            flags: Arc::default(),
            edge_changes: Arc::default(),
            islands: Arc::default(),
            next_vertex: vertices as u32,
            next_face: polygons as u32,
            vertices,
            polygons,
            triangles,
        })
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices
    }
    pub fn face_count(&self) -> usize {
        self.polygons
    }
    pub fn triangle_count(&self) -> usize {
        self.triangles
    }
    pub fn next_vertex(&self) -> u32 {
        self.next_vertex
    }
    pub fn next_face(&self) -> u32 {
        self.next_face
    }
    pub fn loose_edges(&self) -> &WireEdges {
        &self.wires
    }

    pub fn anchors(&self) -> impl Iterator<Item = (&polykeel_core::AnchorId, &crate::AnchorPose)> {
        self.base.polygons().into_iter().flat_map(|m| &m.anchors)
    }

    pub fn vertex_ids(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.next_vertex).filter(|&v| !matches!(self.points.get(v), Some(None)))
    }
    pub fn face_ids(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.next_face).filter(|&f| !matches!(self.faces.get(f), Some(None)))
    }
    #[inline]
    pub fn point(&self, v: u32) -> Option<DVec3> {
        self.points
            .get(v)
            .copied()
            .unwrap_or_else(|| self.base.positions().get(v as usize).copied())
    }
    #[inline]
    pub fn face_vertices(&self, f: u32) -> Option<&[u32]> {
        match self.faces.get(f) {
            Some(face) => face.as_ref().map(|p| p.vertices.as_slice()),
            None => ((f as usize) < self.base.face_count()).then(|| self.base.vertices(f)),
        }
    }
    pub fn face_info(&self, f: u32) -> Option<FaceInfo<'_>> {
        if let Some(face) = self.faces.get(f) {
            return face.as_deref().map(FaceInfo::from);
        }
        let i = f as usize;
        if let Source::Triangles(m) = &self.base.source {
            return (i < m.indices.len()).then(|| FaceInfo {
                material: m.face_materials.get(i).unwrap_or(&self.base.default_slot),
                group: m.face_groups.get(i).and_then(Option::as_ref),
                provenance: m.face_provenance.get(i).copied().unwrap_or(ProvenanceId(0)),
            });
        }
        self.base.polygons()?.faces.get(i).map(FaceInfo::from)
    }
    pub fn face(&self, f: u32) -> Result<PolyFace> {
        match self.faces.get(f) {
            Some(face) => face.as_deref().cloned().ok_or(Invalid("deleted face")),
            None if (f as usize) < self.base.face_count() => Ok(self.base.face(f)),
            _ => Err(Invalid("unknown face")),
        }
    }

    #[inline]
    pub fn flags(&self, edge: Edge) -> EdgeFlags {
        let key = edge_key(edge.0, edge.1);
        self.flags.get(&key).copied().unwrap_or_else(|| {
            self.base
                .polygons()
                .map_or_else(EdgeFlags::default, |m| EdgeFlags {
                    hard: m.hard_edges.contains(&key),
                    seam: m.uv_seams.contains(&key),
                    crease: m.edge_creases.get(&key).copied(),
                })
        })
    }
    pub fn set_flags(&mut self, edge: Edge, value: EdgeFlags) {
        let key = edge_key(edge.0, edge.1);
        if value != self.flags(key) {
            Arc::make_mut(&mut self.flags).insert(key, value);
        }
    }

    #[inline]
    pub fn has_authored_uvs(&self) -> bool {
        match &self.base.source {
            Source::Triangles(m) => !m.corner_uvs.is_empty(),
            _ => self
                .base
                .polygons()
                .unwrap()
                .faces
                .first()
                .and_then(|f| f.corners.first())
                .is_some_and(|c| !c.uvs.is_empty()),
        }
    }

    #[inline]
    pub fn check_topology_edit(&self) -> Result<()> {
        if self
            .base
            .polygons()
            .is_some_and(|m| !m.external_uvs.is_empty())
        {
            return Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::UvRebindRequired,
                message: "topology edits require external UV rebinding".into(),
            });
        }
        Ok(())
    }
    /// A single, fully preflighted mutation may publish in place. If an
    /// edge rank index is live, the transaction journal maintains its bands.
    #[inline]
    pub fn can_commit_directly(&self) -> bool {
        self.touched.is_none() && self.edge_changes.get().is_none()
    }

    fn invalidate_edges(&mut self) {
        if self.edge_changes.get().is_some() || Arc::strong_count(&self.edge_changes) > 1 {
            self.edge_changes = Arc::default();
        }
    }
    fn invalidate_connectivity(&mut self) {
        self.invalidate_edges();
        if self.islands.get().is_some() || Arc::strong_count(&self.islands) > 1 {
            self.islands = Arc::default();
        }
    }

    pub fn add_vertex(&mut self, p: DVec3) -> Result<u32> {
        self.check_topology_edit()?;
        if !p.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        let v = self.next_vertex;
        self.next_vertex = v.checked_add(1).ok_or(Invalid("vertex id overflow"))?;
        self.points.insert(v, Some(p));
        self.vertices += 1;
        Ok(v)
    }

    pub fn move_vertex(&mut self, v: u32, p: DVec3) -> Result<()> {
        if !p.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        self.point(v).ok_or(Invalid("unknown vertex"))?;
        let incident = self.incident_faces(v).to_vec();
        if !incident.is_empty() {
            self.invalidate_edges();
        }
        self.points.insert(v, Some(p));
        for i in incident {
            let mut face = self.face(i)?;
            for c in &mut face.corners {
                c.normal = None;
            }
            self.store_face(i, Some(face));
        }
        Ok(())
    }

    pub fn add_edge(&mut self, edge: Edge) -> Result<()> {
        self.check_topology_edit()?;
        let (a, b) = edge_key(edge.0, edge.1);
        if a == b || self.point(a).is_none() || self.point(b).is_none() || self.has_edge((a, b)) {
            return Err(Invalid("invalid or duplicate edge"));
        }
        self.wires.insert((a, b));
        self.link_vertices(&[a, b]);
        Ok(())
    }

    pub fn delete_edge(&mut self, edge: Edge, cascade: bool) -> Result<()> {
        if self.wires.contains(&edge) {
            self.check_topology_edit()?;
            self.wires.remove(&edge);
            self.set_flags(edge, EdgeFlags::default());
            self.unlink_vertices(&[edge.0, edge.1]);
            return Ok(());
        }
        self.check_topology_edit()?;
        let faces = self.edge_faces(edge);
        if faces.is_empty() {
            return Err(Invalid("unknown edge"));
        }
        if !cascade {
            return Err(Invalid("referenced edge requires cascade or dissolve"));
        }
        if faces.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Invalid("repeated vertex in edge fan"));
        }
        for f in faces {
            self.delete_face(f)?;
        }
        Ok(())
    }

    /// Resolve the whole selection first. Two selected edges can be the
    /// last users of the same face, which must be removed only once.
    pub fn delete_edges(&mut self, edges: &[Edge], cascade: bool) -> Result<()> {
        self.check_topology_edit()?;
        let mut faces = BTreeSet::new();
        let mut wires = Vec::new();
        for &(a, b) in edges {
            let key = edge_key(a, b);
            if self.wires.contains(&key) {
                wires.push(key);
                continue;
            }
            let fan = self.edge_faces(key);
            if fan.is_empty() {
                return Err(Invalid("unknown edge"));
            }
            if !cascade {
                return Err(Invalid("referenced edge requires cascade or dissolve"));
            }
            faces.extend(fan);
        }
        for f in faces {
            self.delete_face(f)?;
        }
        if !wires.is_empty() {
            for key in wires {
                self.wires.remove(&key);
                self.set_flags(key, EdgeFlags::default());
            }
            self.invalidate_connectivity();
        }
        Ok(())
    }

    pub fn delete_vertex(&mut self, v: u32, cascade: bool) -> Result<()> {
        self.check_topology_edit()?;
        self.point(v).ok_or(Invalid("unknown vertex"))?;
        let wires: Vec<_> = self.wires.neighbors(v).iter().map(|&b| (v, b)).collect();
        let faces = SmallVec::<[u32; 8]>::from_slice(self.incident_faces(v));
        if !cascade && (!wires.is_empty() || !faces.is_empty()) {
            return Err(Invalid("referenced vertex requires cascade"));
        }
        if faces.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Invalid("repeated vertex in face fan"));
        }
        let keep_island = !faces.is_empty()
            && wires.is_empty()
            && self.touched.is_none()
            && self.islands.get().is_some()
            && self.intact_ring(v, &faces);
        let saved = keep_island.then(|| std::mem::take(&mut self.islands));
        for f in faces {
            self.delete_face(f)?;
        }
        if let Some(index) = saved {
            self.islands = index;
        }
        for e in wires {
            self.delete_edge(e, false)?;
        }
        self.points.insert(v, None);
        self.vertices -= 1;
        // A vertex with no remaining incident links cannot split an island.
        // All removed links were already accounted for above.
        Ok(())
    }

    pub fn add_face(&mut self, face: PolyFace) -> Result<u32> {
        let ids = &face.vertices;
        // Check a single fan, since every copy of this ring must touch it.
        if let Some(&first) = ids.first() {
            for &i in self.incident_faces(first) {
                let other = self.face_vertices(i).unwrap();
                if other.len() != ids.len() {
                    continue;
                }
                let start = other.iter().position(|&v| v == first).unwrap();
                let n = ids.len();
                if (0..n).all(|j| ids[j] == other[(start + j) % n])
                    || (0..n).all(|j| ids[j] == other[(start + n - j) % n])
                {
                    return Err(Invalid("duplicate face"));
                }
            }
        }
        let id = self.next_face;
        self.write_face(id, Some(face))?;
        Ok(id)
    }
    pub fn replace_face(&mut self, id: u32, face: PolyFace) -> Result<()> {
        self.face_vertices(id).ok_or(Invalid("unknown face"))?;
        self.write_face(id, Some(face))
    }
    pub fn set_provenance(&mut self, id: u32, provenance: ProvenanceId) -> Result<()> {
        let mut f = self.face(id)?;
        f.provenance = provenance;
        self.store_face(id, Some(f));
        Ok(())
    }
    pub fn delete_face(&mut self, id: u32) -> Result<()> {
        self.face_vertices(id).ok_or(Invalid("unknown face"))?;
        self.write_face(id, None)
    }
    fn fan_mut(&mut self, v: u32) -> &mut SmallVec<[u32; 8]> {
        self.fans.get_or_insert_with(v, || {
            if (v as usize) < self.base.positions().len() {
                SmallVec::from_slice(self.base.incidence().fan(v))
            } else {
                SmallVec::new()
            }
        })
    }
    /// Every surface edit changes the same vertex fans. A wire becomes a
    /// surface edge when used in a face. Removing the last use drops that edge.
    fn write_face(&mut self, id: u32, face: Option<PolyFace>) -> Result<()> {
        self.check_topology_edit()?;
        let old = SmallVec::<[u32; 8]>::from_slice(self.face_vertices(id).unwrap_or_default());
        let new = face.as_ref().map_or(&[][..], |f| f.vertices.as_slice());
        if let Some(f) = &face {
            f.check_indices(self.next_vertex as usize)?;
            if f.corners.is_empty() && self.has_authored_uvs() {
                return Err(Invalid("incomplete UV channel"));
            }
            let duplicate = if new.len() <= 8 {
                new.iter().enumerate().any(|(i, v)| new[..i].contains(v))
            } else {
                new.iter().copied().collect::<BTreeSet<_>>().len() != new.len()
            };
            if duplicate || new.iter().any(|&i| self.point(i).is_none()) {
                return Err(Invalid("deleted or repeated vertex in face"));
            }
        }
        if old.is_empty() {
            self.next_face = id.checked_add(1).ok_or(Invalid("face id overflow"))?;
            self.polygons += 1;
        } else {
            self.triangles -= old.len() - 2;
            if new.is_empty() {
                self.polygons -= 1;
            }
        }
        if !new.is_empty() {
            self.triangles += new.len() - 2;
        }
        if old.as_slice() != new {
            for &v in &old {
                if !new.contains(&v) {
                    self.fan_mut(v).retain(|i| *i != id);
                }
            }
            for &v in new {
                if !old.contains(&v) {
                    let fan = self.fan_mut(v);
                    if let Err(i) = fan.binary_search(&id) {
                        fan.insert(i, id);
                    }
                }
            }
            if !self.wires.is_empty() {
                for e in loop_edges(new) {
                    self.wires.remove(&e);
                }
            }
            if !new.is_empty() {
                // Inserting corners preserves all former connections. When
                // replacing a loop after attaching its children, each omitted
                // vertex must still touch the replacement through a live face.
                let joined = self.touched.is_none()
                    && self.islands.get().is_some()
                    && old.iter().all(|v| {
                        new.contains(v)
                            || self.incident_faces(*v).iter().any(|&f| {
                                f != id
                                    && self
                                        .face_vertices(f)
                                        .is_some_and(|ring| ring.iter().any(|x| new.contains(x)))
                            })
                    });
                if joined {
                    self.link_vertices(new);
                } else {
                    self.invalidate_connectivity();
                }
            }
        }
        let deleted = face.is_none();
        self.store_face(id, face);
        if deleted {
            self.unlink_vertices(&old);
        }
        if self.flags.is_empty() && self.base.polygons().is_none() {
            return Ok(());
        }
        for e in loop_edges(&old) {
            if self.flags(e) != EdgeFlags::default() && !self.has_edge(e) {
                self.set_flags(e, EdgeFlags::default());
            }
        }
        Ok(())
    }

    /// Number of overridden records (including tombstones) in the sparse overlay.
    pub fn changed_records(&self) -> (usize, usize) {
        (self.points.len(), self.faces.len())
    }

    fn store_face(&mut self, id: u32, face: Option<PolyFace>) {
        self.faces.insert(id, face.map(Arc::new));
        if let Some(log) = &mut self.touched {
            log.push(id);
        }
    }

    /// Keep a single write set for validation and connectivity. Moving a
    /// vertex also stores its incident loops, even with implicit normals.
    pub fn transaction(
        &mut self,
        mutate: impl FnOnce(&mut Self) -> Result<()>,
        validate: impl FnOnce(&Self, &[u32]) -> Result<()>,
    ) -> Result<()> {
        let mut work = self.clone();
        work.touched = Some(vec![]);
        mutate(&mut work)?;
        if !Arc::ptr_eq(&work.base, &self.base) {
            return Err(Invalid("cannot switch base during an edit"));
        }
        let mut dirty = work.touched.take().ok_or(Invalid("missing edit journal"))?;
        dirty.sort_unstable();
        dirty.dedup();
        validate(&work, &dirty)?;
        work.inherit_islands(self, &dirty);
        work.inherit_edges(self, &dirty);
        if let Some(mut parent) = self.touched.take() {
            parent.extend(dirty);
            work.touched = Some(parent);
        }
        *self = work;
        Ok(())
    }

    /// Remap only at a dense consumer boundary. This is intentionally O(V+F).
    pub fn to_polygons(&self) -> Result<PolyMesh> {
        let mut out = PolyMesh::default();
        if let Some(m) = self.base.polygons() {
            out.anchors.clone_from(&m.anchors);
            out.external_uvs.clone_from(&m.external_uvs);
        }
        let map = self.vertex_remap();
        let remap = |v: u32| map.as_ref().map_or(v, |m| m[v as usize]);
        out.vertices.reserve(self.vertices);
        out.vertices
            .extend(self.vertex_ids().map(|i| self.point(i).unwrap()));
        out.faces.reserve(self.polygons);
        for id in self.face_ids() {
            let mut face = self.face(id)?;
            if map.is_some() {
                for v in &mut face.vertices {
                    *v = remap(*v);
                }
            }
            out.faces.push(face);
        }
        let key = |(a, b): Edge| edge_key(remap(a), remap(b));
        out.loose_edges.extend(self.wires.iter().map(key));
        let mut marked = BTreeSet::new();
        if let Some(m) = self.base.polygons() {
            marked.extend(m.edge_creases.keys().copied());
            marked.extend(&m.hard_edges);
            marked.extend(&m.uv_seams);
        }
        marked.extend(self.flags.keys().copied());
        for e in marked {
            let flags = self.flags(e);
            if flags == EdgeFlags::default() || !self.has_edge(e) {
                continue;
            }
            if flags.hard {
                out.hard_edges.insert(key(e));
            }
            if flags.seam {
                out.uv_seams.insert(key(e));
            }
            if let Some(value) = flags.crease {
                out.edge_creases.insert(key(e), value);
            }
        }
        Ok(out)
    }

    pub fn vertex_remap(&self) -> Option<Vec<u32>> {
        if self.vertices == self.next_vertex as usize {
            return None;
        }
        let mut ids = vec![u32::MAX; self.next_vertex as usize];
        for (i, v) in self.vertex_ids().enumerate() {
            ids[v as usize] = i as u32;
        }
        Some(ids)
    }
}
