use crate::{Result, invalid};
use polykeel_core::*;
use polykeel_ir::{
    AnchorPose, Axis, BuildManifest, CameraMeta, Coordinates, DetailTier, FitMode, Handedness,
    MaterialDef, MeshFit, Orientation, Pivot, PivotSpec, TextureSlot, Unit, UvBindingStatus,
    Variant,
};
pub use polykeel_ir::{AxisConversion, ExportFormat};
use polykeel_mesh::TriMesh;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportPreset {
    Gltf,
    Unity,
    Unreal,
    Godot,
}

#[derive(Clone, Debug)]
pub struct ExportMeshPart {
    pub part_id: PartId,
    pub node_id: NodeId,
    pub name: String,
    pub mesh: TriMesh,
    pub transform: Transform3,
    /// Fallback semantic slot when no per-face slots are present.
    pub material_name: String,
    /// Fallback for slots without a definition in `materials`.
    pub material: MaterialDef,
    pub materials: BTreeMap<MaterialSlotId, MaterialDef>,
    pub tags: Vec<String>,
    pub anchors: BTreeMap<AnchorId, AnchorPose>,
    pub supports: Vec<PartId>,
    pub supported_parts: Vec<PartId>,
    pub detail_tier: DetailTier,
    pub variant: Variant,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    pub uv_binding_status: UvBindingStatus,
    pub authored_uv_channels: Vec<String>,
    pub lod_suffix: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExportRequest {
    pub scene_id: String,
    pub revision: Revision,
    pub input_hash: ContentHash,
    pub preset: ExportPreset,
    pub format: ExportFormat,
    pub axis_conversion: AxisConversion,
    pub pivot: PivotSpec,
    /// Resolved in part-local coordinates.
    pub pivot_anchor_pos: Option<DVec3>,
    pub embed_textures: bool,
    pub output_dir: PathBuf,
    pub base_name: String,
    pub parts: Vec<ExportMeshPart>,
    pub diagnostics: Vec<Diagnostic>,
    pub checks_run: Vec<String>,
    pub skipped_checks: Vec<(String, String)>,
    pub cameras: Vec<CameraMeta>,
}

#[derive(Clone, Debug)]
pub struct ExportBundleResult {
    pub job_id: String,
    pub geometry_path: PathBuf,
    pub mtl_path: Option<PathBuf>,
    pub meta_path: PathBuf,
    pub report_path: PathBuf,
    pub build_path: PathBuf,
    pub losses: Vec<String>,
    pub manifest: BuildManifest,
}

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub orientation: Orientation,
    pub fit: MeshFit,
    pub pivot: PivotSpec,
    /// In oriented, fitted coordinates.
    pub pivot_anchor_pos: Option<DVec3>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            orientation: Orientation {
                up: Axis::PosY,
                forward: Axis::PosZ,
            },
            fit: MeshFit {
                mode: FitMode::Preserve,
                size: None,
            },
            pivot: PivotSpec::Named(Pivot::Preserve),
            pivot_anchor_pos: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportedMesh {
    pub mesh: TriMesh,
    pub bounds: Aabb3,
    pub connected_components: usize,
    pub triangle_count: usize,
    pub material_slots: Vec<MaterialSlotId>,
    /// Imported scalar factors and local MTL image bindings, keyed by slot.
    pub materials: BTreeMap<MaterialSlotId, MaterialDef>,
    /// Only channels absent on some faces. Dense channels live in mesh.corner_uvs.
    pub partial_uvs: BTreeMap<String, Vec<Option<DVec2>>>,
    pub normalization: DMat4,
    pub inverse_normalization: DMat4,
}

impl ExportMeshPart {
    pub(crate) fn output_name(&self) -> String {
        format!(
            "{}{}",
            self.name,
            self.lod_suffix.as_deref().unwrap_or_default()
        )
    }

    pub(crate) fn validate(&self, mesh: &TriMesh) -> Result<()> {
        mesh.validate()?;
        self.transform.matrix()?;
        if mesh.indices.is_empty()
            || mesh.indices.len() > u32::MAX as usize / 3
            || mesh.positions.len() > u32::MAX as usize
        {
            return Err(invalid("empty or oversized mesh"));
        }
        if mesh.geometry_hash()? != self.geometry_hash || mesh.topology_hash() != self.topology_hash
        {
            return Err(invalid(format!("{}: stale mesh hashes", self.part_id)));
        }
        if mesh.face_materials.is_empty() {
            MaterialSlotId::new(&self.material_name)?;
        }
        if self
            .authored_uv_channels
            .iter()
            .any(|name| !mesh.corner_uvs.contains_key(name))
        {
            return Err(invalid("missing authored UV channel"));
        }
        for def in std::iter::once(&self.material).chain(self.materials.values()) {
            if def
                .textures
                .values()
                .any(|b| b.uri.is_some() == b.resource.is_some())
            {
                return Err(invalid("expected exactly one texture source"));
            }
            if def
                .base_color
                .iter()
                .flatten()
                .copied()
                .chain(def.metallic)
                .chain(def.roughness)
                .any(|v| !(0.0..=1.).contains(&v))
                || def
                    .emissive
                    .is_some_and(|e| !e.is_finite() || e.min_element() < 0.)
            {
                return Err(invalid("invalid material factor"));
            }
        }
        Ok(())
    }

    pub(crate) fn pivot(&self, req: &ExportRequest) -> Result<DVec3> {
        if matches!(req.pivot, PivotSpec::Named(Pivot::Origin)) {
            let local = self
                .transform
                .matrix()?
                .inverse()
                .transform_point3(DVec3::ZERO);
            if !local.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            return Ok(local);
        }
        pivot_offset(&req.pivot, req.pivot_anchor_pos, &self.mesh)
    }

    pub(crate) fn slot<'a>(&'a self, mesh: &'a TriMesh, face: usize) -> &'a str {
        mesh.face_materials
            .get(face)
            .map_or(&self.material_name, MaterialSlotId::as_str)
    }

    pub(crate) fn slots(&self, mesh: &TriMesh) -> Result<Vec<MaterialSlotId>> {
        if mesh.face_materials.is_empty() {
            return Ok(vec![MaterialSlotId::new(&self.material_name)?]);
        }
        Ok(mesh
            .face_materials
            .iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect())
    }

    // A preview projection is shader-only. Never infer authored data from material hints.
    pub(crate) fn channels<'a>(&self, mesh: &'a TriMesh) -> Vec<&'a str> {
        let external = matches!(
            self.uv_binding_status,
            UvBindingStatus::Attached | UvBindingStatus::Derived
        );
        let mut names: Vec<_> = mesh
            .corner_uvs
            .keys()
            .filter(|name| self.authored_uv_channels.contains(name) || external)
            .map(String::as_str)
            .collect();
        names.sort_by_key(|&name| name != "uv0");
        names
    }

    pub(crate) fn albedo_channel(&self, channels: &[&str]) -> Result<usize> {
        self.albedo_channel_for(&self.material, channels)
    }

    pub(crate) fn albedo_channel_for(&self, def: &MaterialDef, channels: &[&str]) -> Result<usize> {
        match def
            .textures
            .get(&TextureSlot::Albedo)
            .and_then(|b| b.uv_channel.as_deref())
        {
            Some(name) => channels
                .iter()
                .position(|&n| n == name)
                .ok_or_else(|| invalid(format!("{}: missing albedo channel {name}", self.part_id))),
            None => Ok(0),
        }
    }
}

pub(crate) fn coordinates() -> Coordinates {
    Coordinates {
        handedness: Handedness::Rh,
        up: Axis::PosY,
        forward: Axis::PosZ,
        unit: Unit::M,
    }
}

pub(crate) fn pivot_offset(
    pivot: &PivotSpec,
    anchor: Option<DVec3>,
    mesh: &TriMesh,
) -> Result<DVec3> {
    let bounds = mesh
        .compute_aabb()
        .ok_or_else(|| invalid("missing finite bounds"))?;
    let offset = match *pivot {
        PivotSpec::Point(p) => p,
        PivotSpec::Named(Pivot::Preserve | Pivot::Origin) => DVec3::ZERO,
        PivotSpec::Named(Pivot::BoundsCenter) => bounds.center(),
        PivotSpec::Named(Pivot::BottomCenter) => bounds.center().with_y(bounds.min.y),
        PivotSpec::Named(Pivot::Anchor) => anchor.ok_or_else(|| invalid("missing pivot anchor"))?,
    };
    if !offset.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    Ok(offset)
}

pub(crate) fn normal(mesh: &TriMesh, corner: usize) -> Result<DVec3> {
    let n = mesh.corner_normals.get(corner).copied().unwrap_or_else(|| {
        let [a, b, c] = mesh.indices[corner / 3].map(|i| mesh.positions[i as usize]);
        (b - a).cross(c - a)
    });
    n.try_normalize()
        .ok_or_else(|| invalid("invalid face or corner normal"))
}

fn axis(axis: Axis) -> DVec3 {
    match axis {
        Axis::PosX => DVec3::X,
        Axis::NegX => -DVec3::X,
        Axis::PosY => DVec3::Y,
        Axis::NegY => -DVec3::Y,
        Axis::PosZ => DVec3::Z,
        Axis::NegZ => -DVec3::Z,
    }
}

fn components(mesh: &TriMesh) -> usize {
    fn root(parents: &mut [usize], mut i: usize) -> usize {
        while parents[i] != i {
            parents[i] = parents[parents[i]];
            i = parents[i];
        }
        i
    }
    let mut parents = vec![usize::MAX; mesh.positions.len()];
    let mut count = 0;
    for face in &mesh.indices {
        let [a, b, c] = face.map(|v| {
            let i = v as usize;
            if parents[i] == usize::MAX {
                parents[i] = i;
                count += 1;
            }
            root(&mut parents, i)
        });
        for v in [b, c] {
            if v != a && parents[v] != a {
                parents[v] = a;
                count -= 1;
            }
        }
    }
    count
}

impl ImportedMesh {
    pub(crate) fn new(
        mut mesh: TriMesh,
        mut partial_uvs: BTreeMap<String, Vec<Option<DVec2>>>,
    ) -> Result<Self> {
        for (channel, values) in &partial_uvs {
            if values.len() != mesh.indices.len() * 3
                || values.iter().flatten().any(|v| !v.is_finite())
            {
                return Err(invalid("invalid imported UV stream"));
            }
            if values.iter().all(Option::is_some) {
                mesh.corner_uvs
                    .insert(channel.clone(), values.iter().flatten().copied().collect());
            }
        }
        partial_uvs.retain(|name, _| !mesh.corner_uvs.contains_key(name));
        mesh.validate()?;
        if mesh.indices.is_empty() {
            return Err(invalid("no triangles"));
        }
        let bounds = mesh
            .compute_aabb()
            .ok_or_else(|| invalid("missing bounds"))?;
        Ok(Self {
            bounds,
            materials: BTreeMap::new(),
            connected_components: components(&mesh),
            triangle_count: mesh.indices.len(),
            material_slots: mesh
                .face_materials
                .chunk_by(|a, b| a == b)
                .map(|run| &run[0])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .cloned()
                .collect(),
            mesh,
            partial_uvs,
            normalization: DMat4::IDENTITY,
            inverse_normalization: DMat4::IDENTITY,
        })
    }

    /// Orient and fit the flattened scene once. The inverse maps back to source space.
    pub fn normalized(mut self, options: &ImportOptions) -> Result<Self> {
        let up = axis(options.orientation.up);
        let forward = axis(options.orientation.forward);
        if up.dot(forward) != 0. {
            return Err(invalid("parallel up and forward"));
        }
        let basis = DMat4::from_cols(
            up.cross(forward).extend(0.),
            up.extend(0.),
            forward.extend(0.),
            DMat4::IDENTITY.w_axis,
        )
        .transpose();
        let size = basis.transform_vector3(self.bounds.size()).abs();
        let mut scale = DVec3::ONE;
        if options.fit.mode != FitMode::Preserve {
            let target = options
                .fit
                .size
                .ok_or_else(|| invalid("missing fit size"))?;
            if !target.is_finite() || target.min_element() <= 0. {
                return Err(invalid("invalid fit size"));
            }
            let ratios = target / size;
            scale = match options.fit.mode {
                FitMode::Contain => DVec3::splat(ratios.min_element()),
                FitMode::Cover => DVec3::splat(ratios.max_element()),
                _ => ratios,
            };
            if !scale.is_finite() || scale.min_element() <= 0. {
                return Err(invalid("cannot fit zero extent"));
            }
        }
        let matrix = DMat4::from_scale(scale) * basis;
        for p in &mut self.mesh.positions {
            *p = matrix.transform_point3(*p);
        }
        let normals = matrix.inverse().transpose();
        for n in &mut self.mesh.corner_normals {
            *n = normals.transform_vector3(*n).normalize();
        }
        let pivot = pivot_offset(&options.pivot, options.pivot_anchor_pos, &self.mesh)?;
        for p in &mut self.mesh.positions {
            *p -= pivot;
        }
        self.mesh.validate()?;
        self.bounds = self
            .mesh
            .compute_aabb()
            .ok_or_else(|| invalid("invalid fitted bounds"))?;
        self.normalization = DMat4::from_translation(-pivot) * matrix * self.normalization;
        self.inverse_normalization = self.normalization.inverse();
        Ok(self)
    }
}
