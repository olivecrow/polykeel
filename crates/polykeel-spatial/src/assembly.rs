use crate::{MeshBlas, Result, Triangle, WorldTlas, expanded, transform_bounds};
use polykeel_core::{
    Aabb3, AnchorId, DMat4, DVec3, MaterialSlotId, PartId, PolykeelError::InvalidGeometry,
    SceneInstanceId, Transform3,
};
use polykeel_mesh::{AnchorPose, TriMesh};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AssemblyKey {
    pub scene_instance: Option<SceneInstanceId>,
    pub part_id: PartId,
}

impl From<PartId> for AssemblyKey {
    fn from(part_id: PartId) -> Self {
        Self {
            scene_instance: None,
            part_id,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlacedPart {
    pub key: AssemblyKey,
    pub mesh: Arc<TriMesh>,
    pub blas: Arc<MeshBlas>,
    pub transform: Transform3,
    pub world_aabb: Aabb3,
    /// Anchor poses in unscaled local coordinates.
    pub anchors: BTreeMap<AnchorId, AnchorPose>,
    pub material_slot: MaterialSlotId,
    pub tags: Vec<String>,
    pub detail_tier: String,
    pub variant: String,
}

impl PlacedPart {
    pub fn new(
        key: AssemblyKey,
        mesh: Arc<TriMesh>,
        transform: Transform3,
        material_slot: MaterialSlotId,
    ) -> Result<Self> {
        let blas = Arc::new(MeshBlas::build(&mesh)?);
        let world_aabb = transform_bounds(
            blas.bounds().ok_or(InvalidGeometry("empty part"))?,
            transform.matrix()?,
        );
        Ok(Self {
            key,
            mesh,
            blas,
            transform,
            world_aabb,
            anchors: BTreeMap::new(),
            material_slot,
            tags: vec![],
            detail_tier: String::new(),
            variant: String::new(),
        })
    }
    pub fn set_transform(&mut self, transform: Transform3) -> Result<()> {
        let b = transform_bounds(
            self.blas.bounds().ok_or(InvalidGeometry("empty part"))?,
            transform.matrix()?,
        );
        if !b.min.is_finite() || !b.max.is_finite() {
            return Err(polykeel_core::PolykeelError::NonFinite);
        }
        self.world_aabb = b;
        self.transform = transform;
        Ok(())
    }
    pub fn matrix(&self) -> DMat4 {
        self.transform.matrix().expect("validated part transform")
    }
    pub fn world_triangle(&self, i: usize) -> Triangle {
        let t = self.transform;
        let mut tri = self
            .blas
            .triangle(i)
            .map(|p| t.translation + t.rotation * (p * t.scale));
        if t.scale.x * t.scale.y * t.scale.z < 0. {
            tri.swap(1, 2);
        }
        tri
    }
    pub fn triangles(&self) -> impl Iterator<Item = Triangle> + '_ {
        (0..self.mesh.indices.len()).map(|i| self.world_triangle(i))
    }
    pub fn world_vertices(&self) -> impl Iterator<Item = DVec3> + '_ {
        let m = self.matrix();
        self.mesh
            .positions
            .iter()
            .map(move |&p| m.transform_point3(p))
    }
}

#[derive(Default, Clone, Debug)]
pub struct SpatialRelationGraph {
    /// Supported part -> supporting parts.
    pub supports: BTreeMap<AssemblyKey, BTreeSet<AssemblyKey>>,
    /// Support -> parts that must be rechecked when it moves or disappears.
    pub supported_parts: BTreeMap<AssemblyKey, BTreeSet<AssemblyKey>>,
    pub dependents: BTreeMap<AssemblyKey, BTreeSet<AssemblyKey>>,
}
impl SpatialRelationGraph {
    pub fn add_support(&mut self, part: &AssemblyKey, support: &AssemblyKey) {
        self.supported_parts
            .entry(support.clone())
            .or_default()
            .insert(part.clone());
        self.supports
            .entry(part.clone())
            .or_default()
            .insert(support.clone());
    }
}

#[derive(Default, Clone, Debug)]
pub struct SceneAssembly {
    pub parts: BTreeMap<AssemblyKey, PlacedPart>,
    pub tlas: WorldTlas,
    pub relations: SpatialRelationGraph,
}

impl SceneAssembly {
    pub fn new(parts: impl IntoIterator<Item = PlacedPart>) -> Result<Self> {
        let mut map = BTreeMap::new();
        let mut shared = BTreeMap::new();
        let mut by_mesh = BTreeMap::new();
        for mut p in parts {
            // Retained parts keep these Arc addresses live for the entire build.
            let ptr = Arc::as_ptr(&p.mesh);
            if let Some(blas) = by_mesh.get(&ptr) {
                p.blas = Arc::clone(blas);
            } else {
                p.blas = shared
                    .entry(p.mesh.geometry_hash()?)
                    .or_insert_with(|| p.blas.clone())
                    .clone();
                by_mesh.insert(ptr, p.blas.clone());
            }
            p.set_transform(p.transform)?;
            if map.insert(p.key.clone(), p).is_some() {
                return Err(InvalidGeometry("duplicate assembly key"));
            }
        }
        let tlas = WorldTlas::build(map.values())?;
        Ok(Self {
            parts: map,
            tlas,
            relations: SpatialRelationGraph::default(),
        })
    }

    pub fn set_transform(&mut self, key: &AssemblyKey, t: Transform3) -> Result<()> {
        let p = self
            .parts
            .get_mut(key)
            .ok_or(InvalidGeometry("unknown part"))?;
        p.set_transform(t)?;
        self.tlas.refit(p)
    }

    /// Retain support intent until the caller finishes comparing old and new checks.
    pub fn remove_part(&mut self, key: &AssemblyKey) -> Result<Option<PlacedPart>> {
        let old = self.parts.remove(key);
        if old.is_some() {
            self.tlas = WorldTlas::build(self.parts.values())?;
        }
        Ok(old)
    }

    /// None denotes absence before insertion or after deletion. Include the motion corridor.
    pub fn affected_parts_for_change(
        &self,
        changed_part: &AssemblyKey,
        old_aabb: Option<Aabb3>,
        new_aabb: Option<Aabb3>,
    ) -> BTreeSet<AssemblyKey> {
        let mut result = BTreeSet::from([changed_part.clone()]);
        if let Some(b) = old_aabb.into_iter().chain(new_aabb).reduce(Aabb3::union) {
            result.extend(self.tlas.query_aabb_instances(expanded(b, 1e-6)));
        }
        for index in [
            &self.relations.supports,
            &self.relations.supported_parts,
            &self.relations.dependents,
        ] {
            if let Some(neighbors) = index.get(changed_part) {
                result.extend(neighbors.iter().cloned());
            }
        }
        result
    }
}
