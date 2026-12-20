//! Scene declarations. Geometry, node inputs and projection targets form a dependency graph.
use crate::{Extensions, selector::*, wire};
use polykeel_core::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

choices! {
    DetailTier { Graybox, Rough, Detailed }
    WorkflowStage { Graybox, Rough, Overview, Detailed, BakeHandoff, Dressing }
    Variant { Default, High, Low, Collision, Proxy }
    Axis { #[serde(rename = "+X")] PosX, #[serde(rename = "-X")] NegX, #[serde(rename = "+Y")] PosY, #[serde(rename = "-Y")] NegY, #[serde(rename = "+Z")] PosZ, #[serde(rename = "-Z")] NegZ }
    TextureSlot { Albedo, Normal, Roughness, Metallic, Ao, Emissive, Opacity }
    CheckpointProfile { Preview, Final }
    Binding { Semantic, Frozen }
    UvBindingStatus { None, Attached, Derived, RebindRequired }
    Preserve { Anchors, Creases, Boundary, FaceGroups }
    ResourceKind { Scene, Mesh, UvAttachment, Texture, Checkpoint }
    PreviewProjection { LocalBox, WorldBox }
    ColorSpace { Srgb, Linear }
    NormalConvention { OpenglYPlus, DirectxYMinus }
    TextureChannel { R, G, B, A, Rgb, Rgba }
    WrapMode { Repeat, Clamp, Mirror }
    FilterMode { Nearest, Linear }
    Alignment { Position, Frame }
    SupportMode { Solve, Validate }
    Projection { Perspective, Orthographic }
    OutputFormat { Glb, Gltf, Obj, Png }
    FitMode { Contain, Cover, Stretch, Preserve }
    BooleanMode { Union, Subtract, Intersect }
    Caps { None, Start, End, Both }
    LatheMode { Solid, Open }
    SweepFrame { Bishop }
    ArchStyle { Round, Pointed, Ogee }
    SolidifyMode { Planar, Shell }
    FieldShape { Sphere, Capsule, Box, Torus, RoundedBox, Cylinder, Ellipsoid, Cone, Plane, HeightNoise }
    FieldMode { Union, Difference, Intersection, SmoothUnion, SmoothDifference, SmoothIntersection }
    SurfaceMethod { SurfaceNets, DualContouring }
    ColliderKind { Bounds, Box, Sphere, Capsule, ConvexHull }
    CurveFrame { Upright, Bishop }
    SubdivideScheme { CatmullClark }
    Boundary { Preserve, Smooth }
    FairMethod { Taubin, Laplacian }
    BlendMode { SmoothUnion, SmoothDifference }
    WeldScope { Boundary, Selected, Part }
    KeepSide { Positive, Negative }
    CoplanarPolicy { Keep, Discard }
    UvMethod { Planar, Box, Cylindrical, Spherical, WorldTiled }
    UvOutput { Authored, Preview }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneDocument {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    #[serde(default = "wire::metres", deserialize_with = "wire::units")]
    pub units: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, ParameterValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resources: BTreeMap<String, ResourceDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<MaterialSlotId, MaterialDef>,
    pub nodes: BTreeMap<NodeId, NodeOp>,
    pub parts: BTreeMap<PartId, PartDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub instances: BTreeMap<InstanceId, InstanceDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub relations: BTreeMap<String, RelationDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, CheckDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cameras: BTreeMap<String, CameraDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_stage: Option<WorkflowStage>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<SceneInstanceId, SceneReferenceDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, RefinementLayerDef>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub active_layers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

pub type UvAttachments = BTreeMap<String, String>;
pub type RoleTags = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParameterValue {
    Number(f64),
    Bool(bool),
    Text(#[serde(deserialize_with = "wire::text")] String),
    Vec2(DVec2),
    Vec3(DVec3),
    Vec4([f64; 4]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PivotSpec {
    Named(Pivot),
    Point(DVec3),
}

choices! { Pivot { Preserve, Origin, BottomCenter, BoundsCenter, Anchor } }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TileSize {
    Uniform(#[serde(deserialize_with = "wire::positive")] f64),
    Pair(#[serde(deserialize_with = "wire::size2")] DVec2),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectionAxis {
    Axis(Axis),
    Direction(#[serde(deserialize_with = "wire::direction")] DVec3),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum AnchorDef {
    Pose(AnchorPose),
    Binding { bind: Box<SelectorAst> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RelationTarget {
    Part(PartId),
    Anchor(AnchorRef),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceDef {
    #[serde(deserialize_with = "wire::text")]
    pub uri: String,
    pub kind: ResourceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<ContentHash>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

impl ResourceDef {
    pub fn prefab(name: &str) -> Self {
        Self {
            kind: ResourceKind::Scene,
            uri: format!("{name}.json"),
            hash: None,
            extensions: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct MaterialDef {
    #[serde(
        default,
        deserialize_with = "wire::opt_rgba",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_color: Option<[f64; 4]>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unit",
        skip_serializing_if = "Option::is_none"
    )]
    pub metallic: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unit",
        skip_serializing_if = "Option::is_none"
    )]
    pub roughness: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_emission",
        skip_serializing_if = "Option::is_none"
    )]
    pub emissive: Option<DVec3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertex_tint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_projection: Option<PreviewProjection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_tile_size: Option<TileSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hints: Option<MaterialHints>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub textures: BTreeMap<TextureSlot, TextureBinding>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialHints {
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub trim_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferred_axis: Option<Axis>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct TextureBinding {
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub resource: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_space: Option<ColorSpace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_convention: Option<NormalConvention>,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub uv_channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_select: Option<TextureChannel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sampler: Option<Sampler>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sampler {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap_u: Option<WrapMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap_v: Option<WrapMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_filter: Option<FilterMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mag_filter: Option<FilterMode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartDef {
    pub geometry: NodeId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialSlotId>,
    #[serde(
        default,
        deserialize_with = "wire::texts",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub tags: Vec<String>,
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
    #[serde(default, with = "wire::transform")]
    pub transform: Transform3,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub anchors: BTreeMap<AnchorId, AnchorDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub material_overrides: Vec<MaterialOverride>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<ModifierDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_tier: Option<DetailTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<Variant>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<Variant, VariantOverride>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uv_attachments: UvAttachments,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<NodeId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialSlotId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modifiers: Option<Vec<ModifierDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material_overrides: Option<Vec<MaterialOverride>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uv_attachments: Option<UvAttachments>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDef {
    pub part: PartId,
    #[serde(default, with = "wire::transform")]
    pub transform: Transform3,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialSlotId>,
    #[serde(
        default,
        deserialize_with = "wire::opt_texts",
        skip_serializing_if = "Option::is_none"
    )]
    pub tags: Option<Vec<String>>,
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
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabOverride {
    /// Relative placement path, scoped to the source scene.
    pub target: String,
    pub field: String,
    pub value: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_hash: Option<ContentHash>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneReferenceDef {
    #[serde(
        default,
        deserialize_with = "wire::id",
        skip_serializing_if = "String::is_empty"
    )]
    pub resource: String,
    /// Unpacked groups retain a local coordinate frame and editable scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<Box<SceneDocument>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<PrefabOverride>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_tier: Option<DetailTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<Variant>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub active_layers: Option<Vec<String>>,
    #[serde(default, with = "wire::transform")]
    pub transform: Transform3,
    #[serde(
        default,
        deserialize_with = "wire::opt_texts",
        skip_serializing_if = "Option::is_none"
    )]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementLayerDef {
    pub enabled: bool,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub requires: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_tier: Option<DetailTier>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unique",
        skip_serializing_if = "Option::is_none"
    )]
    pub parts: Option<Vec<PartId>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unique",
        skip_serializing_if = "Option::is_none"
    )]
    pub modifiers: Option<Vec<ModifierRef>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unique",
        skip_serializing_if = "Option::is_none"
    )]
    pub references: Option<Vec<SceneInstanceId>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierRef {
    pub part: PartId,
    pub modifier_id: ModifierId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialOverride {
    pub selector: SelectorAst,
    pub material: MaterialSlotId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorRef {
    pub part: PartId,
    pub anchor: AnchorId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorPose {
    pub position: DVec3,
    #[serde(
        default,
        deserialize_with = "wire::opt_direction",
        skip_serializing_if = "Option::is_none"
    )]
    pub axis: Option<DVec3>,
    #[serde(
        default,
        deserialize_with = "wire::opt_rotation",
        skip_serializing_if = "Option::is_none"
    )]
    pub frame: Option<DQuat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RelationDef {
    Attach {
        source: AnchorRef,
        target: AnchorRef,
        align: Alignment,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SupportedBy {
        part: PartId,
        support: PartId,
        mode: SupportMode,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    OnTopOf {
        part: PartId,
        support: PartId,
        #[serde(skip_serializing_if = "Option::is_none")]
        gap: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    OffsetFrom {
        source: RelationTarget,
        target: RelationTarget,
        offset: DVec3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Align {
        source: RelationTarget,
        target: RelationTarget,
        #[serde(deserialize_with = "wire::direction")]
        axis: DVec3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Between {
        part: PartId,
        start: RelationTarget,
        end: RelationTarget,
        #[serde(
            default,
            deserialize_with = "wire::opt_unit",
            skip_serializing_if = "Option::is_none"
        )]
        t: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    AlongPath {
        part: PartId,
        path: CurvePath,
        #[serde(deserialize_with = "wire::unit")]
        t: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    LookAt {
        part: PartId,
        target: RelationTarget,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        up_hint: Option<DVec3>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SnapToSurface {
        part: PartId,
        target: Box<SelectorAst>,
        #[serde(deserialize_with = "wire::direction")]
        direction: DVec3,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        max_distance: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Inside {
        part: PartId,
        container: PartId,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        clearance: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    KeepClear {
        part: PartId,
        #[serde(deserialize_with = "wire::nonempty_set")]
        obstacles: Vec<PartId>,
        #[serde(deserialize_with = "wire::nonnegative")]
        clearance: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckDef {
    Support {
        #[serde(deserialize_with = "wire::required_names")]
        relations: Vec<String>,
        #[serde(deserialize_with = "wire::nonnegative")]
        max_gap: f64,
        #[serde(deserialize_with = "wire::unit")]
        min_area_ratio: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Sweep {
        part: PartId,
        pivot: AnchorRef,
        range_deg: DVec2,
        #[serde(deserialize_with = "wire::nonempty_set")]
        obstacles: Vec<PartId>,
        #[serde(deserialize_with = "wire::nonnegative")]
        clearance: f64,
        #[serde(deserialize_with = "wire::positive")]
        tolerance: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Penetration {
        #[serde(deserialize_with = "wire::nonempty_set")]
        parts: Vec<PartId>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        tolerance: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FloorGap {
        #[serde(deserialize_with = "wire::nonempty_set")]
        parts: Vec<PartId>,
        floor: PartId,
        #[serde(deserialize_with = "wire::nonnegative")]
        max_gap: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ExposedCoplanar {
        #[serde(deserialize_with = "wire::nonempty_set")]
        parts: Vec<PartId>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        tolerance: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Clearance {
        part: PartId,
        #[serde(deserialize_with = "wire::nonempty_set")]
        obstacles: Vec<PartId>,
        #[serde(deserialize_with = "wire::nonnegative")]
        clearance: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Topology {
        #[serde(deserialize_with = "wire::nonempty_set")]
        parts: Vec<PartId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    LodDeviation {
        part: PartId,
        reference: Variant,
        variant: Variant,
        #[serde(deserialize_with = "wire::nonnegative")]
        max_distance: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_unit",
            skip_serializing_if = "Option::is_none"
        )]
        max_silhouette_delta: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_names",
            skip_serializing_if = "Option::is_none"
        )]
        cameras: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraDef {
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
        deserialize_with = "wire::opt_fov",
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
pub struct OutputDef {
    pub format: OutputFormat,
    #[serde(deserialize_with = "wire::text")]
    pub path: String,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileHole {
    #[serde(deserialize_with = "wire::id")]
    pub id: String,
    #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
    pub points: Vec<DVec2>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurvePath {
    Polyline {
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        points: Vec<DVec3>,
    },
    CubicBezier {
        points: [DVec3; 4],
    },
    CatmullRom {
        #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
        points: Vec<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        closed: Option<bool>,
        #[serde(
            default,
            deserialize_with = "wire::opt_unit",
            skip_serializing_if = "Option::is_none"
        )]
        tension: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoftSection {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<NodeId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pole: Option<DVec3>,
    #[serde(default, with = "wire::transform")]
    pub transform: Transform3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecalVolume {
    pub center: DVec3,
    #[serde(deserialize_with = "wire::size3")]
    pub size: DVec3,
    #[serde(
        default,
        deserialize_with = "wire::opt_rotation",
        skip_serializing_if = "Option::is_none"
    )]
    pub rotation_xyzw: Option<DQuat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshFit {
    pub mode: FitMode,
    #[serde(
        default,
        deserialize_with = "wire::opt_size3",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<DVec3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orientation {
    pub up: Axis,
    pub forward: Axis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repair {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weld: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recompute_normals: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_degenerate: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_holes: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(
        default,
        deserialize_with = "wire::opt_count64",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_triangles: Option<u64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_count64",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_vertices: Option<u64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_count64",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionOffset {
    pub selector: SelectorAst,
    pub offset: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeOp {
    Box {
        min: DVec3,
        #[serde(deserialize_with = "wire::size3")]
        size: DVec3,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        chamfer: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Cylinder {
        center: DVec3,
        #[serde(deserialize_with = "wire::direction")]
        axis: DVec3,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Sphere {
        center: DVec3,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_segments",
            skip_serializing_if = "Option::is_none"
        )]
        segments: Option<u32>,
        #[serde(
            default,
            deserialize_with = "wire::opt_rings",
            skip_serializing_if = "Option::is_none"
        )]
        rings: Option<u32>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Plane {
        center: DVec3,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        normal: Option<DVec3>,
        #[serde(deserialize_with = "wire::size2")]
        size: DVec2,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        up_hint: Option<DVec3>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Disk {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::direction")]
        normal: DVec3,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Profile {
        #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
        outer: Vec<DVec2>,
        #[serde(skip_serializing_if = "Option::is_none")]
        holes: Option<Vec<ProfileHole>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        fillet_radius: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        bevel: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ProfileBoolean {
        mode: BooleanMode,
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        inputs: Vec<NodeId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Extrude {
        profile: NodeId,
        #[serde(deserialize_with = "wire::positive")]
        depth: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        direction: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        caps: Option<Caps>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        chamfer: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tags_by_role: Option<RoleTags>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Lathe {
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        profile_rh: Vec<DVec2>,
        #[serde(deserialize_with = "wire::turn")]
        angle_deg: f64,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        mode: LatheMode,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        caps: Option<Caps>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tags_by_role: Option<RoleTags>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Sweep {
        profile: NodeId,
        path: CurvePath,
        frame: SweepFrame,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        up_hint: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_count",
            skip_serializing_if = "Option::is_none"
        )]
        segments: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        caps: Option<Caps>,
        #[serde(
            default,
            deserialize_with = "wire::opt_at_least_one",
            skip_serializing_if = "Option::is_none"
        )]
        miter_limit: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Solidify {
        input: NodeId,
        mode: SolidifyMode,
        #[serde(deserialize_with = "wire::positive")]
        thickness: f64,
        #[serde(deserialize_with = "wire::signed_unit")]
        offset: f64,
        fill_rim: bool,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    LinearArray {
        input: NodeId,
        #[serde(deserialize_with = "wire::count")]
        count: u32,
        #[serde(deserialize_with = "wire::direction")]
        step: DVec3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RadialArray {
        input: NodeId,
        center: DVec3,
        #[serde(deserialize_with = "wire::direction")]
        axis: DVec3,
        #[serde(deserialize_with = "wire::count")]
        count: u32,
        #[serde(deserialize_with = "wire::turn")]
        angle_deg: f64,
        include_end: bool,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    GridArray {
        input: NodeId,
        count: [u32; 3],
        step: DVec3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Mirror {
        input: NodeId,
        #[serde(deserialize_with = "wire::direction")]
        normal: DVec3,
        point: DVec3,
        #[serde(skip_serializing_if = "Option::is_none")]
        merge: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Union {
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        inputs: Vec<NodeId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Subtract {
        base: NodeId,
        #[serde(deserialize_with = "wire::nonempty_set")]
        cutters: Vec<NodeId>,
        #[serde(
            default,
            deserialize_with = "wire::opt_text",
            skip_serializing_if = "Option::is_none"
        )]
        cut_tag: Option<String>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Intersect {
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        inputs: Vec<NodeId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ImportMesh {
        #[serde(deserialize_with = "wire::id")]
        resource: String,
        fit: MeshFit,
        orientation: Orientation,
        pivot: PivotSpec,
        #[serde(skip_serializing_if = "Option::is_none")]
        pivot_anchor: Option<AnchorId>,
        repair: Repair,
        budget: Budget,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Loft {
        #[serde(deserialize_with = "wire::min_items::<_, _, 2>")]
        sections: Vec<LoftSection>,
        #[serde(skip_serializing_if = "Option::is_none")]
        closed_v: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        preserve_samples: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        caps: Option<Caps>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tags_by_role: Option<RoleTags>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FieldPrimitive {
        shape: FieldShape,
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        radius: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        start: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        end: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_size3",
            skip_serializing_if = "Option::is_none"
        )]
        size: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        major_radius: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        minor_radius: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        radii: Option<Box<DVec3>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        bottom_radius: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        top_radius: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        normal: Option<Box<DVec3>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        amplitude: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        frequency: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        octaves: Option<u8>,
        #[serde(skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Transform {
        input: NodeId,
        #[serde(with = "wire::transform")]
        transform: Transform3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FieldTransform {
        input: NodeId,
        #[serde(with = "wire::transform")]
        transform: Transform3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FieldDisplace {
        input: NodeId,
        amplitude: f64,
        #[serde(deserialize_with = "wire::positive")]
        frequency: f64,
        octaves: u8,
        seed: u64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FieldBoolean {
        mode: FieldMode,
        inputs: [NodeId; 2],
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        k: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FieldSurface {
        field: NodeId,
        method: SurfaceMethod,
        #[serde(deserialize_with = "wire::positive")]
        voxel_size: f64,
        bounds: Aabb3,
        #[serde(deserialize_with = "wire::count64")]
        max_cells: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        mask: Option<Box<SpatialMask>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ProjectDecal {
        #[serde(deserialize_with = "wire::nonempty_set")]
        target_parts: Vec<PartId>,
        volume: DecalVolume,
        #[serde(deserialize_with = "wire::nonnegative")]
        normal_offset: f64,
        depth_bias: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ProxyCollider {
        input: NodeId,
        kind: ColliderKind,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ProjectionCage {
        low: NodeId,
        #[serde(deserialize_with = "wire::nonnegative")]
        offset: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        region_offsets: Option<Vec<RegionOffset>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Cone {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(deserialize_with = "wire::nonnegative")]
        bottom_radius: f64,
        #[serde(deserialize_with = "wire::nonnegative")]
        top_radius: f64,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Icosphere {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        subdivisions: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Capsule {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(deserialize_with = "wire::count")]
        rings: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Torus {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(deserialize_with = "wire::positive")]
        major_radius: f64,
        #[serde(deserialize_with = "wire::positive")]
        minor_radius: f64,
        #[serde(deserialize_with = "wire::segments")]
        major_segments: u32,
        #[serde(deserialize_with = "wire::segments")]
        minor_segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Prism {
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(deserialize_with = "wire::segments")]
        sides: u32,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Tube {
        path: CurvePath,
        #[serde(deserialize_with = "wire::positive")]
        outer_radius: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        inner_radius: Option<f64>,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Arch {
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<ArchStyle>,
        #[serde(deserialize_with = "wire::positive")]
        width: f64,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(deserialize_with = "wire::positive")]
        depth: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        arch_height: Option<f64>,
        #[serde(deserialize_with = "wire::count")]
        segments: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Grid {
        #[serde(deserialize_with = "wire::size2")]
        size: DVec2,
        #[serde(deserialize_with = "wire::count")]
        subdivisions_x: u32,
        #[serde(deserialize_with = "wire::count")]
        subdivisions_y: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        center: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        normal: Option<DVec3>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Rope {
        path: CurvePath,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::segments")]
        segments: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        twist_deg: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Ribbon {
        path: CurvePath,
        #[serde(deserialize_with = "wire::positive")]
        width: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        thickness: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        twist_deg: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        up_hint: Option<DVec3>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    CurveWall {
        path: CurvePath,
        #[serde(deserialize_with = "wire::positive")]
        height: f64,
        #[serde(deserialize_with = "wire::positive")]
        thickness: f64,
        frame: CurveFrame,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    CurveShell {
        path: CurvePath,
        profile: NodeId,
        #[serde(deserialize_with = "wire::positive")]
        thickness: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_signed_unit",
            skip_serializing_if = "Option::is_none"
        )]
        offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Molding {
        path: CurvePath,
        profile: NodeId,
        #[serde(skip_serializing_if = "Option::is_none")]
        frame: Option<CurveFrame>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    PolyBuild {
        #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
        vertices: Vec<DVec3>,
        #[serde(deserialize_with = "wire::min_items::<_, _, 1>")]
        faces: Vec<Vec<u32>>,
        #[serde(
            default,
            deserialize_with = "wire::opt_unique",
            skip_serializing_if = "Option::is_none"
        )]
        edges: Option<Vec<[u32; 2]>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        face_tags: Option<Vec<Vec<String>>>,
        #[serde(
            default,
            deserialize_with = "wire::opt_names",
            skip_serializing_if = "Option::is_none"
        )]
        edge_keys: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Checkpoint {
        #[serde(deserialize_with = "wire::id")]
        checkpoint_id: String,
        #[serde(deserialize_with = "wire::id")]
        resource: String,
        geometry_hash: ContentHash,
        topology_hash: ContentHash,
        profile: CheckpointProfile,
        #[serde(skip_serializing_if = "Option::is_none")]
        retain_recipe: Option<bool>,
        #[serde(
            default,
            deserialize_with = "wire::opt_id",
            skip_serializing_if = "Option::is_none"
        )]
        recipe_ref: Option<String>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeBreakup {
    #[serde(deserialize_with = "wire::nonnegative")]
    pub amplitude: f64,
    #[serde(deserialize_with = "wire::positive")]
    pub scale: f64,
    pub seed: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshEdit {
    AddVertex {
        position: DVec3,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    MoveVertex {
        target: EditTarget,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        translation: Option<DVec3>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    DeleteVertex {
        target: EditTarget,
        #[serde(skip_serializing_if = "Option::is_none")]
        cascade: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    AddEdge {
        vertices: [u32; 2],
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    DeleteEdge {
        target: EditTarget,
        #[serde(skip_serializing_if = "Option::is_none")]
        cascade: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    HeightStamp {
        target: EditTarget,
        png_hex: String,
        center: DVec3,
        direction: DVec3,
        up: DVec3,
        size: DVec2,
        height: f64,
        #[serde(default, deserialize_with = "wire::unit")]
        falloff: f64,
        #[serde(default, deserialize_with = "wire::unit")]
        midlevel: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SubdivideSelected {
        target: EditTarget,
        #[serde(skip_serializing_if = "Option::is_none")]
        smooth: Option<bool>,
        #[serde(deserialize_with = "wire::count")]
        levels: u32,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ConnectEdge {
        vertices: [u32; 2],
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SplitEdge {
        target: EditTarget,
        #[serde(
            default,
            deserialize_with = "wire::opt_fraction",
            skip_serializing_if = "Option::is_none"
        )]
        t: Option<f64>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    DissolveEdge {
        target: EditTarget,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    CreateFace {
        vertices: Vec<u32>,
        #[serde(
            default,
            deserialize_with = "wire::opt_texts",
            skip_serializing_if = "Option::is_none"
        )]
        tags: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    DeleteFace {
        target: EditTarget,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    InsetFace {
        target: EditTarget,
        #[serde(deserialize_with = "wire::positive")]
        width: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_text",
            skip_serializing_if = "Option::is_none"
        )]
        tag: Option<String>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ExtrudeFace {
        target: EditTarget,
        #[serde(
            default,
            deserialize_with = "wire::opt_text",
            skip_serializing_if = "Option::is_none"
        )]
        tag: Option<String>,
        #[serde(deserialize_with = "wire::nonzero")]
        distance: f64,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Transform {
        target: EditTarget,
        #[serde(skip_serializing_if = "Option::is_none")]
        translation: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_rotation",
            skip_serializing_if = "Option::is_none"
        )]
        rotation_xyzw: Option<DQuat>,
        #[serde(
            default,
            deserialize_with = "wire::opt_scale3",
            skip_serializing_if = "Option::is_none"
        )]
        scale: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pivot: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        space: Option<Space>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Tag {
        target: EditTarget,
        #[serde(deserialize_with = "wire::text")]
        tag: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        remove: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

// Keep the common stack fields on every variant, as on the wire.
macro_rules! modifiers {
    ($($kind:ident { $($params:tt)* })*) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
        pub enum ModifierDef {
            $($kind {
                id: ModifierId,
                enabled: bool,
                #[serde(skip_serializing_if="Option::is_none")]
                selector: Option<Box<SelectorAst>>,
                #[serde(skip_serializing_if="Option::is_none")]
                mask: Option<Box<SpatialMask>>,
                #[serde(skip_serializing_if="Option::is_none")]
                binding: Option<Binding>,
                #[serde(default,deserialize_with="wire::opt_unique",skip_serializing_if="Option::is_none")]
                preserve: Option<Vec<Preserve>>,
                #[serde(default,deserialize_with="wire::opt_unit",skip_serializing_if="Option::is_none")]
                strength: Option<f64>,
                #[serde(default,skip_serializing_if="Extensions::is_empty")]
                extensions: Extensions,
                $($params)*
            }),*
        }

        impl ModifierDef {
            pub fn id(&self) -> &ModifierId {
                match self { $(Self::$kind { id, .. } => id),* }
            }
            pub fn enabled(&self) -> bool {
                match self { $(Self::$kind { enabled, .. } => *enabled),* }
            }
            pub(crate) fn has_modulation(&self) -> bool {
                match self { $(Self::$kind { mask,binding,preserve,strength,.. } =>
                    mask.is_some() || binding.is_some() || preserve.is_some() || strength.is_some()),* }
            }
            pub fn selector(&self) -> Option<&SelectorAst> {
                match self { $(Self::$kind { selector, .. } => selector.as_deref()),* }
            }
        }
    };
}

modifiers! {
    Crease {
        #[serde(deserialize_with = "wire::nonnegative")]
        sharpness: f64,
    }
    Subdivide {
        scheme: SubdivideScheme,
        preview_levels: u32,
        final_levels: u32,
        boundary: Boundary,
    }
    Fair {
        method: FairMethod,
        #[serde(deserialize_with = "wire::count")]
        iterations: u32,
    }
    Displace {
        #[serde(default, deserialize_with = "wire::opt_direction", skip_serializing_if = "Option::is_none")]
        direction: Option<DVec3>,
        amount: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
        #[serde(default, deserialize_with = "wire::opt_positive", skip_serializing_if = "Option::is_none")]
        frequency: Option<f64>,
    }
    SmoothShading {
        #[serde(deserialize_with = "wire::angle")]
        angle_deg: f64,
    }
    HardEdge {}
    UvSeam {}
    QemDecimate {
        #[serde(deserialize_with = "wire::ratio")]
        target_ratio: f64,
        #[serde(default, deserialize_with = "wire::opt_nonnegative", skip_serializing_if = "Option::is_none")]
        max_error: Option<f64>,
    }
    ProjectionCage {
        #[serde(deserialize_with = "wire::nonnegative")]
        offset: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        region_offsets: Option<Vec<RegionOffset>>,
    }
    FieldBlend {
        field: NodeId,
        mode: BlendMode,
        #[serde(deserialize_with = "wire::positive")]
        k: f64,
    }
    Bend {
        axis: Axis,
        pivot: DVec3,
        interval: [f64; 2],
        toward: Axis,
        angle_deg: f64,
    }
    Taper {
        axis: Axis,
        pivot: DVec3,
        interval: [f64; 2],
        #[serde(deserialize_with = "wire::positive")]
        end_scale: f64,
    }
    Twist {
        axis: Axis,
        pivot: DVec3,
        interval: [f64; 2],
        angle_deg: f64,
    }
    CurveDeform {
        path: CurvePath,
        axis: Axis,
        source: [f64; 2],
        #[serde(default, deserialize_with = "wire::opt_positive", skip_serializing_if = "Option::is_none")]
        tolerance: Option<f64>,
    }
    ProjectVertices {
        #[serde(deserialize_with = "wire::nonempty_set")]
        target_parts: Vec<PartId>,
        #[serde(deserialize_with = "wire::direction")]
        direction: DVec3,
        #[serde(deserialize_with = "wire::positive")]
        max_distance: f64,
        #[serde(default)]
        normal_offset: f64,
        #[serde(default)]
        keep_on_miss: bool,
    }
    TransferSurface {
        source_part: PartId,
        #[serde(deserialize_with = "wire::positive")]
        max_distance: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        normals: Option<bool>,
        #[serde(default, deserialize_with = "wire::names", skip_serializing_if = "Vec::is_empty")]
        uv_channels: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        materials: Option<bool>,
    }
    Cleanup {
        #[serde(skip_serializing_if = "Option::is_none")]
        repair: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        weld: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dissolve: Option<bool>,
    }
    LoopCut {
        edge: [u32;2],
        #[serde(default, deserialize_with = "wire::opt_fraction", skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        allow_boundary: Option<bool>,
    }
    BridgeLoops {
        #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
        first: Vec<u32>,
        #[serde(deserialize_with = "wire::min_items::<_, _, 3>")]
        second: Vec<u32>,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        reverse: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        material: Option<MaterialSlotId>,
        #[serde(default, deserialize_with = "wire::opt_text", skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    }
    Bisect {
        space: Space,
        point: DVec3,
        #[serde(deserialize_with = "wire::direction")]
        normal: DVec3,
        keep: KeepSide,
        #[serde(default)]
        cap: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        cap_material: Option<MaterialSlotId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        coplanar: Option<CoplanarPolicy>,
        #[serde(default, deserialize_with = "wire::opt_text", skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    }
    MeshEdit {
        #[serde(deserialize_with = "wire::min_items::<_, _, 1>")]
        edits: Vec<MeshEdit>,
    }
    SoftMove {
        target: Box<EditTarget>,
        #[serde(skip_serializing_if = "Option::is_none")]
        translation: Option<DVec3>,
        #[serde(default, deserialize_with = "wire::opt_rotation", skip_serializing_if = "Option::is_none")]
        rotation_xyzw: Option<DQuat>,
        #[serde(default, deserialize_with = "wire::opt_scale3", skip_serializing_if = "Option::is_none")]
        scale: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pivot: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        space: Option<Space>,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::nonnegative")]
        falloff: f64,
        curve: FalloffCurve,
        distance_metric: DistanceMetric,
    }
    Weld {
        #[serde(deserialize_with = "wire::nonnegative")]
        distance: f64,
        scope: WeldScope,
        #[serde(default, deserialize_with = "wire::opt_nonnegative", skip_serializing_if = "Option::is_none")]
        max_displacement: Option<f64>,
    }
    EdgeFinish {
        #[serde(skip_serializing_if = "Option::is_none")]
        clamp_overlap: Option<bool>,
        #[serde(deserialize_with = "wire::nonnegative")]
        width: f64,
        #[serde(deserialize_with = "wire::count")]
        segments: u32,
        #[serde(deserialize_with = "wire::angle")]
        angle_deg: f64,
        weighted_normals: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        breakup: Option<EdgeBreakup>,
    }
    EdgeCurve {
        #[serde(skip_serializing_if = "Option::is_none")]
        clamp_overlap: Option<bool>,
        #[serde(deserialize_with = "wire::positive")]
        width: f64,
        #[serde(deserialize_with = "wire::count")]
        segments: u32,
        #[serde(default, deserialize_with = "wire::opt_unit", skip_serializing_if = "Option::is_none")]
        profile: Option<f64>,
    }
    UvProject {
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        method: UvMethod,
        #[serde(skip_serializing_if = "Option::is_none")]
        tile_size: Option<TileSize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<DVec3>,
        #[serde(skip_serializing_if = "Option::is_none")]
        axis: Option<ProjectionAxis>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rotate_deg: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        space: Option<Space>,
        output: UvOutput,
        #[serde(skip_serializing_if = "Option::is_none")]
        check_instance_phase: Option<bool>,
    }
    UvTransform {
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        #[serde(default, deserialize_with = "wire::opt_scale2", skip_serializing_if = "Option::is_none")]
        scale: Option<DVec2>,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<DVec2>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rotate_deg: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        flip_u: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        flip_v: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pivot: Option<DVec2>,
    }
}

impl ModifierDef {
    /// Old documents can still be decoded for snapshot export. No patch can add these.
    pub fn legacy_surface(&self) -> bool {
        matches!(
            self,
            Self::UvSeam { .. } | Self::UvProject { .. } | Self::UvTransform { .. }
        ) || matches!(self, Self::TransferSurface {uv_channels,..} if !uv_channels.is_empty())
    }
}

impl SceneDocument {
    pub fn require_modeling_scope(&self) -> Result<(), PolykeelError> {
        if self.parts.values().any(|p| {
            p.modifiers
                .iter()
                .chain(
                    p.variants
                        .values()
                        .flat_map(|v| v.modifiers.iter().flatten()),
                )
                .any(ModifierDef::legacy_surface)
        }) || self.materials.values().any(|m| {
            m.metallic.is_some()
                || m.roughness.is_some()
                || m.emissive.is_some()
                || m.textures.keys().any(|slot| *slot != TextureSlot::Albedo)
        }) {
            return Err(crate::invalid(
                "Legacy UV recipe (including uv_seam) or PBR factors. Use compile with params.legacy_snapshot=true to archive a GLB. Use external UV attachments and slot colors for new work.",
            ));
        }
        for m in self.materials.values() {
            if m.vertex_tint.is_some() {
                return Err(crate::invalid(
                    "vertex_tint is unsupported. Keep existing colors or use legacy_snapshot",
                ));
            }
            if m.preview_tile_size.is_some() && m.preview_projection.is_none() {
                return Err(crate::invalid(
                    "preview_tile_size requires preview_projection",
                ));
            }
            for binding in m.textures.values() {
                binding.require_albedo()?;
            }
        }
        for child in self.references.values().filter_map(|r| r.local.as_deref()) {
            child.require_modeling_scope()?;
        }
        Ok(())
    }
}

impl TextureBinding {
    pub(crate) fn require_albedo(&self) -> Result<(), PolykeelError> {
        if self.normal_convention.is_some()
            || self.channel_select.is_some()
            || self.color_space == Some(ColorSpace::Linear)
        {
            return Err(crate::invalid(
                "albedo uses sRGB. Linear color_space, normal_convention and channel_select are unsupported. Use legacy_snapshot for older scenes",
            ));
        }
        Ok(())
    }
}
