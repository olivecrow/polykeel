//! External mesh exchange and build sidecars.
use crate::{Extensions, scene::*, wire};
use polykeel_core::*;
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use std::collections::BTreeMap;
choices! {
    Handedness { #[serde(rename = "RH")] Rh, #[serde(rename = "LH")] Lh }
    Unit { M, Cm }
    UvExportKind { UvHandoffExport }
    AttachmentKind { UvAttachment }
    UvEncoding { Float32x2 }
    UvIndexing { Corner }
    AttachmentStatus { Attached, Derived }
    ChannelSource { External, UvProject }
    CageSource { LowPoly }
    BakeKind { BakeHandoff }
}

choices! {
    ExportFormat { Glb, Gltf, Obj }
    AxisConversion { Standard, Importer, Exporter }
    BuildStatus { Pending, Running, Completed, Failed, Cancelled }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coordinates {
    pub handedness: Handedness,
    pub up: Axis,
    pub forward: Axis,
    pub unit: Unit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvHandoffExport {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    pub kind: UvExportKind,
    #[serde(deserialize_with = "wire::id")]
    pub asset_id: String,
    pub part_id: PartId,
    pub variant: Variant,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    #[serde(deserialize_with = "wire::count64")]
    pub corner_count: u64,
    #[serde(deserialize_with = "wire::text")]
    pub mesh_path: String,
    #[serde(deserialize_with = "wire::text")]
    pub corner_map_path: String,
    #[serde(deserialize_with = "wire::unique")]
    pub material_slots: Vec<MaterialSlotId>,
    #[serde(deserialize_with = "wire::unique")]
    pub feature_groups: Vec<FeatureId>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unique",
        skip_serializing_if = "Option::is_none"
    )]
    pub uv_seam_edges: Option<Vec<EdgeRef>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unique",
        skip_serializing_if = "Option::is_none"
    )]
    pub hard_edges: Option<Vec<EdgeRef>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub existing_uv_channels: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub authored_uv_channels: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvAttachment {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    pub kind: AttachmentKind,
    pub part_id: PartId,
    pub variant: Variant,
    pub source_topology_hash: ContentHash,
    pub source_geometry_hash: ContentHash,
    #[serde(deserialize_with = "wire::id")]
    pub channel: String,
    pub encoding: UvEncoding,
    pub indexing: UvIndexing,
    pub corner_map: CornerMap,
    pub data: UvData,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<AttachmentStatus>,
    #[serde(
        default,
        deserialize_with = "transforms",
        skip_serializing_if = "Option::is_none"
    )]
    pub derived_transform: Option<Vec<UvTransform>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_source: Option<ChannelSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_mapping_hash: Option<ContentHash>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HighPoly {
    #[serde(deserialize_with = "wire::text")]
    pub path: String,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LowPoly {
    #[serde(deserialize_with = "wire::text")]
    pub path: String,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    pub uv_binding_status: UvBindingStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cage {
    #[serde(deserialize_with = "wire::text")]
    pub path: String,
    pub source: CageSource,
    pub topology_hash: ContentHash,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakeHandoff {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    pub kind: BakeKind,
    #[serde(deserialize_with = "wire::id")]
    pub asset_id: String,
    pub coordinates: Coordinates,
    #[serde(deserialize_with = "bake_pairs")]
    pub pairs: Vec<BakePair>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvTransform {
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub channel: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_scale2",
        skip_serializing_if = "Option::is_none"
    )]
    pub scale: Option<DVec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<DVec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotate_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flip_u: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flip_v: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot: Option<DVec2>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakePair {
    pub part_id: PartId,
    #[serde(deserialize_with = "wire::id")]
    pub pair_id: String,
    pub pivot: PivotSpec,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot_anchor: Option<AnchorId>,
    pub high_poly: HighPoly,
    pub low_poly: LowPoly,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cage: Option<Cage>,
    pub id_mapping: BTreeMap<String, MappedId>,
    #[serde(deserialize_with = "wire::unique")]
    pub material_slots: Vec<MaterialSlotId>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetMeta {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub asset_id: String,
    pub input_hash: ContentHash,
    pub coordinates: Coordinates,
    pub parts: Vec<PartMeta>,
    pub cameras: Vec<CameraMeta>,
    #[serde(deserialize_with = "export_profile")]
    pub export_profile: ExportProfile,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartMeta {
    pub part_id: PartId,
    pub node_id: NodeId,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub zone_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub building_id: Option<String>,
    #[serde(deserialize_with = "wire::texts")]
    pub tags: Vec<String>,
    #[serde(deserialize_with = "wire::unique")]
    pub supports: Vec<PartId>,
    #[serde(deserialize_with = "wire::unique")]
    pub supported_parts: Vec<PartId>,
    pub anchors: BTreeMap<AnchorId, AnchorPose>,
    #[serde(deserialize_with = "wire::names")]
    pub cameras: Vec<String>,
    #[serde(deserialize_with = "wire::texts")]
    pub mesh_refs: Vec<String>,
    #[serde(deserialize_with = "wire::unique")]
    pub material_slots: Vec<MaterialSlotId>,
    pub detail_tier: DetailTier,
    pub variant: Variant,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    pub corner_count: u64,
    pub uv_binding_status: UvBindingStatus,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub bake_pair_refs: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub authored_uv_channels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoint_source: Option<CheckpointSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_bindings: Option<BTreeMap<TextureSlot, TextureBinding>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraMeta {
    #[serde(deserialize_with = "wire::id")]
    pub camera_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    pub position: DVec3,
    pub target: DVec3,
    #[serde(
        default,
        deserialize_with = "wire::opt_direction",
        skip_serializing_if = "Option::is_none"
    )]
    pub up: Option<DVec3>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub fov_deg: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub ortho_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportProfile {
    #[serde(deserialize_with = "wire::text")]
    pub preset: String,
    pub format: ExportFormat,
    pub axis_conversion: AxisConversion,
    #[serde(deserialize_with = "wire::text")]
    pub import_profile: String,
    pub pivot: PivotSpec,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot_anchor: Option<AnchorId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildManifest {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::text")]
    pub job_id: String,
    pub input_hash: ContentHash,
    pub status: BuildStatus,
    #[serde(deserialize_with = "wire::text")]
    pub polykeel_version: String,
    #[serde(deserialize_with = "backends")]
    pub kernel_backends: BTreeMap<String, String>,
    pub outputs: Vec<BuildOutput>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointSource {
    #[serde(deserialize_with = "wire::id")]
    pub checkpoint_id: String,
    pub retain_recipe: bool,
    pub profile: CheckpointProfile,
}

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EdgeRef {
    Id(#[serde(deserialize_with = "wire::id")] String),
    Indices(#[serde(deserialize_with = "wire::edge")] [u32; 2]),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CornerMap {
    Path(#[serde(deserialize_with = "wire::text")] String),
    Indices(#[serde(deserialize_with = "wire::nonempty_set")] Vec<u32>),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UvData {
    Path(#[serde(deserialize_with = "wire::text")] String),
    Inline(#[serde(deserialize_with = "wire::min_items::<_, _, 1>")] Vec<DVec2>),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MappedId {
    Name(#[serde(deserialize_with = "wire::text")] String),
    Index(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum BuildOutput {
    Sha256 {
        #[serde(deserialize_with = "wire::text")]
        path: String,
        #[serde(deserialize_with = "wire::text")]
        kind: String,
        #[serde(deserialize_with = "wire::digest")]
        sha256: String,
        bytes: u64,
    },
    Blake3 {
        #[serde(deserialize_with = "wire::text")]
        path: String,
        #[serde(deserialize_with = "wire::text")]
        kind: String,
        #[serde(deserialize_with = "wire::digest")]
        blake3: String,
        bytes: u64,
    },
}

fn transforms<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<UvTransform>>, D::Error> {
    let transforms = Vec::<UvTransform>::deserialize(d)?;
    if transforms.iter().any(|t| {
        t.scale.is_none()
            && t.offset.is_none()
            && t.rotate_deg.is_none()
            && t.flip_u.is_none()
            && t.flip_v.is_none()
    }) {
        return Err(D::Error::custom("empty derived UV transform"));
    }
    Ok(Some(transforms))
}

fn bake_pairs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<BakePair>, D::Error> {
    let pairs = wire::min_items::<_, BakePair, 1>(d)?;
    for pair in &pairs {
        if matches!(pair.pivot, PivotSpec::Named(Pivot::Anchor)) && pair.pivot_anchor.is_none() {
            return Err(D::Error::custom("missing bake pivot_anchor"));
        }
        for id in pair.id_mapping.keys() {
            NodeId::new(id).map_err(D::Error::custom)?;
        }
    }
    Ok(pairs)
}

fn export_profile<'de, D: Deserializer<'de>>(d: D) -> Result<ExportProfile, D::Error> {
    let profile = ExportProfile::deserialize(d)?;
    if matches!(profile.pivot, PivotSpec::Named(Pivot::Anchor)) && profile.pivot_anchor.is_none() {
        return Err(D::Error::custom("missing export pivot_anchor"));
    }
    if profile.format != ExportFormat::Obj && profile.axis_conversion == AxisConversion::Exporter {
        return Err(D::Error::custom("invalid glTF axis conversion"));
    }
    Ok(profile)
}

fn backends<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    let names = BTreeMap::<String, String>::deserialize(d)?;
    for (key, name) in &names {
        NodeId::new(key).map_err(D::Error::custom)?;
        if name.is_empty() {
            return Err(D::Error::custom("empty backend name"));
        }
    }
    Ok(names)
}
