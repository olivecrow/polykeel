//! Domain patches, validation, inspection and response types.
use crate::{Extensions, invalid, scene::*, selector::*, validation::lookup, wire};
use polykeel_core::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
choices! {
    #[derive(Default)]
    ResponseMode { #[default] Compact, Full }
    CapturePreset { Quick384, Vision512, Detail768, Review1024, Showcase1080, Sheet4, Custom }
    CaptureStyle { Wireframe, SimpleLit, TexturedLit, LitWire, TexturedWire }
    ViewDirection { Front, Back, Right, Left, Top, Bottom, IsoFr, IsoFl, IsoBr, IsoBl }
    CompareBase { BaseRevision, None }
    ModifierPath {
        Selector, Mask, Binding, Preserve, Strength, Sharpness,
        Scheme, PreviewLevels, FinalLevels, Boundary, Method, Iterations,
        Direction, Amount, Seed, Frequency, AngleDeg, TargetRatio,
        MaxError, Offset, RegionOffsets, Field, Mode, K,
        Edits, Target, Translation, RotationXyzw, Scale, Pivot,
        Space, Radius, Falloff, Curve, DistanceMetric, Distance,
        Scope, MaxDisplacement, Width, Segments, WeightedNormals, Breakup, ClampOverlap,
        Profile, Channel, TileSize, Origin, Axis, RotateDeg,
        Output, FlipU, FlipV, Path, Source, Tolerance, TargetParts, MaxDistance,
        NormalOffset, KeepOnMiss, First, Second, Reverse, Material, Tag,
        Point, Normal, Keep, Cap, CapMaterial, Coplanar
    }
    #[derive(Default)]
    ValidationScope { #[default] Affected, All }
    InspectMode { Clay, MaterialPreview, Wireframe, ControlCage, FaceNormal, HardEdge, CreaseMask, PartId, ErrorOverlay, Depth, XRay }
    CreaseMaskChannel { Crease, UvSeam, ModifierWeight }
    Frame { Target, TargetAndContext, Manual }
    WireScope { Polygon, Triangle, Selected }
    Visibility { Scene, Isolate, Ghost }
    CompareLayer { ReferenceOnly, ModelOnly, Overlay }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchRequest {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    pub base_revision: Revision,
    #[serde(deserialize_with = "wire::text")]
    pub operation_id: String,
    #[serde(deserialize_with = "wire::min_items::<_, _, 1>")]
    pub ops: Vec<PatchOp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validate: Option<ValidateRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspect: Option<InspectRequest>,
    #[serde(default, skip_serializing_if = "ResponseMode::is_compact")]
    pub response_mode: ResponseMode,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchResult {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    pub base_revision: Revision,
    #[serde(deserialize_with = "wire::text")]
    pub operation_id: String,
    pub applied: bool,
    pub new_revision: Revision,
    #[serde(deserialize_with = "wire::unique")]
    pub changed_parts: Vec<PartId>,
    #[serde(deserialize_with = "wire::unique")]
    pub recomputed_nodes: Vec<NodeId>,
    pub recomputed_geometry: u64,
    #[serde(deserialize_with = "wire::names")]
    pub invalidated_checks: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(deserialize_with = "wire::texts")]
    pub resolved_diagnostics: Vec<String>,
    pub artifacts: Vec<ArtifactRef>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    #[serde(deserialize_with = "wire::text")]
    pub path: String,
    #[serde(deserialize_with = "wire::text")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateRequest {
    #[serde(default)]
    pub scope: ValidationScope,
    #[serde(
        default,
        deserialize_with = "wire::opt_required_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub checks: Option<Vec<String>>,
    #[serde(default = "fatal", deserialize_with = "wire::severities")]
    pub reject_on: Vec<Severity>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectRequest {
    pub target: CaptureTarget,
    #[serde(
        default,
        deserialize_with = "wire::opt_required_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub views: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<InspectMode>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub overlay: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_camera: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<CaptureSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crease_mask_channel: Option<CreaseMaskChannel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<CapturePreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<CaptureDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<ViewDistance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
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
    #[serde(
        default,
        deserialize_with = "wire::opt_nonnegative",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<CaptureStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire_color: Option<WireColor>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub wire_width: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unit",
        skip_serializing_if = "Option::is_none"
    )]
    pub wire_opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire_scope: Option<WireScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolate: Option<bool>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub hide: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_rings: Option<u32>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub refs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare_layer: Option<CompareLayer>,
    #[serde(
        default,
        deserialize_with = "wire::opt_msaa",
        skip_serializing_if = "Option::is_none"
    )]
    pub msaa: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct TransformPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<DVec3>,
    #[serde(
        default,
        deserialize_with = "wire::opt_rotation",
        skip_serializing_if = "Option::is_none"
    )]
    pub rotation_xyzw: Option<DQuat>,
    #[serde(
        default,
        deserialize_with = "wire::opt_scale3",
        skip_serializing_if = "Option::is_none"
    )]
    pub scale: Option<DVec3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatchOp {
    SetParameter {
        #[serde(deserialize_with = "wire::id")]
        parameter: String,
        value: ParameterValue,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ReplaceNode {
        node: NodeId,
        value: Box<NodeOp>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    InsertModifier {
        part: PartId,
        modifier: Box<ModifierDef>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<ModifierId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        after: Option<ModifierId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetModifierEnabled {
        part: PartId,
        modifier_id: ModifierId,
        enabled: bool,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetModifierParameter {
        part: PartId,
        modifier_id: ModifierId,
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<ModifierPath>,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        params: Option<BTreeMap<ModifierPath, Value>>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ReplaceModifier {
        part: PartId,
        modifier_id: ModifierId,
        modifier: Box<ModifierDef>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    MoveModifier {
        part: PartId,
        modifier_id: ModifierId,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<ModifierId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        after: Option<ModifierId>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RemoveModifier {
        part: PartId,
        modifier_id: ModifierId,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetMask {
        part: PartId,
        modifier_id: ModifierId,
        #[serde(deserialize_with = "wire::nullable")]
        mask: Option<SpatialMask>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetLayer {
        #[serde(deserialize_with = "wire::id")]
        layer: String,
        enabled: bool,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetVariant {
        part: PartId,
        variant: Variant,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Override {
        target: String,
        field: String,
        value: Value,
    },
    RevertOverride {
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<String>,
    },
    ApplyOverride {
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        to: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_hash: Option<ContentHash>,
    },
    MakeUnique {
        target: String,
        #[serde(deserialize_with = "wire::id")]
        name: String,
    },
    CreateVariant {
        target: String,
        #[serde(deserialize_with = "wire::id")]
        name: String,
    },
    Unpack {
        target: String,
    },
    UnpackAll {
        target: String,
    },
    EditGroup {
        target: String,
        ops: Vec<PatchOp>,
    },
    SetReference {
        reference: SceneInstanceId,
        value: SceneReferenceDef,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RemoveReference {
        reference: SceneInstanceId,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    AttachUv {
        part: PartId,
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        #[serde(deserialize_with = "wire::id")]
        resource: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        variant: Option<Variant>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    DetachUv {
        part: PartId,
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        variant: Option<Variant>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    AddPart {
        part: PartId,
        value: Box<PartDef>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RemovePart {
        part: PartId,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetTransform {
        part: PartId,
        transform: TransformPatch,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetMaterial {
        part: PartId,
        material: MaterialSlotId,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetRelation {
        #[serde(deserialize_with = "wire::id")]
        relation: String,
        value: Box<RelationDef>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RemoveRelation {
        #[serde(deserialize_with = "wire::id")]
        relation: String,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetAnchor {
        part: PartId,
        anchor: AnchorId,
        value: AnchorDef,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ReplaceAsset {
        #[serde(deserialize_with = "wire::id")]
        resource: String,
        value: ResourceDef,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetCheck {
        #[serde(deserialize_with = "wire::id")]
        check: String,
        value: CheckDef,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetCamera {
        #[serde(deserialize_with = "wire::id")]
        camera: String,
        value: CameraDef,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    SetTexture {
        material: MaterialSlotId,
        slot: TextureSlot,
        texture: TextureBinding,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    UvProject {
        part: PartId,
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
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    UvTransform {
        part: PartId,
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        #[serde(
            default,
            deserialize_with = "wire::opt_scale2",
            skip_serializing_if = "Option::is_none"
        )]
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
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ResetUvTransform {
        part: PartId,
        #[serde(deserialize_with = "wire::id")]
        channel: String,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    FreezeModifiers {
        part: PartId,
        through: ModifierId,
        #[serde(deserialize_with = "wire::id")]
        checkpoint_id: String,
        retain_recipe: bool,
        profile: CheckpointProfile,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ThawCheckpoint {
        part: PartId,
        #[serde(deserialize_with = "wire::id")]
        checkpoint_id: String,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    CollapseModifiers {
        part: PartId,
        through: ModifierId,
        #[serde(deserialize_with = "wire::id")]
        checkpoint_id: String,
        #[serde(deserialize_with = "wire::confirmed")]
        confirm_destructive: bool,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

impl ResponseMode {
    pub(crate) fn is_compact(&self) -> bool {
        *self == Self::Compact
    }
}
fn fatal() -> Vec<Severity> {
    vec![Severity::Fatal]
}
impl Default for ValidateRequest {
    fn default() -> Self {
        Self {
            scope: ValidationScope::Affected,
            checks: None,
            reject_on: fatal(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum CaptureTarget {
    Snapshot(SnapshotTarget),
    Element(ElementRef),
    Parts(#[serde(deserialize_with = "wire::nonempty_set")] Vec<PartId>),
    /// Evaluated placement paths, distinct from local IDs and element handles.
    Path(#[serde(deserialize_with = "wire::capture_path")] String),
    Paths(#[serde(deserialize_with = "wire::capture_paths")] Vec<String>),
    Selector(Box<SelectorAst>),
    Anchor(AnchorRef),
    Feature {
        #[serde(deserialize_with = "wire::text")]
        feature: String,
    },
    Tag {
        #[serde(deserialize_with = "wire::text")]
        tag: String,
    },
    Diagnostic {
        #[serde(deserialize_with = "wire::text")]
        diagnostic: String,
    },
    Bounds(Aabb3),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CaptureDirection {
    View(ViewDirection),
    Vector(#[serde(deserialize_with = "wire::direction")] DVec3),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Compare {
    Base(CompareBase),
    Revision(Revision),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CaptureSize {
    Square(#[serde(deserialize_with = "wire::count")] u32),
    Rect(#[serde(deserialize_with = "wire::dimensions")] [u32; 2]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireColor {
    Hex(#[serde(deserialize_with = "wire::hex_color")] String),
    Rgba(#[serde(deserialize_with = "wire::rgba")] [f64; 4]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ViewDistance {
    Auto(#[serde(deserialize_with = "wire::auto")] String),
    Metres(#[serde(deserialize_with = "wire::positive")] f64),
}

impl InspectRequest {
    pub fn from_value(v: serde_json::Value) -> Result<Self, PolykeelError> {
        let request: Self = wire::from_value(v)?;
        request.validate()?;
        Ok(request)
    }
    pub fn parse_json(input: &str) -> Result<Self, PolykeelError> {
        let request: Self = wire::parse(input)?;
        request.validate()?;
        Ok(request)
    }
    pub fn validate(&self) -> Result<(), PolykeelError> {
        if self.preset == Some(CapturePreset::Custom) && self.size.is_none() {
            return Err(invalid("custom capture needs size"));
        }
        if (self.mode == Some(InspectMode::CreaseMask)) != self.crease_mask_channel.is_some() {
            return Err(invalid("crease_mask requires its own channel"));
        }
        if let (Some(isolate), Some(visibility)) = (self.isolate, self.visibility)
            && isolate != (visibility == Visibility::Isolate)
        {
            return Err(invalid("isolate and visibility disagree"));
        }
        if let CaptureTarget::Selector(s) = &self.target {
            s.validate()?
        }
        Ok(())
    }

    fn check_target(&self, scene: &SceneDocument) -> Result<(), PolykeelError> {
        // Linked children are available only after evaluation. Check the
        // local placement here, then resolve the full path against the world.
        let check_path = |path: &str| -> Result<(), PolykeelError> {
            if let Some((root, child)) = path.split_once('/') {
                if scene.references.contains_key(&SceneInstanceId::new(root)?) {
                    return Ok(());
                }
                let id = InstanceId::new(child)?;
                if lookup(&scene.instances, &id, "instance")?.part.as_str() != root {
                    return Err(invalid("wrong instance for capture target"));
                }
                Ok(())
            } else {
                scene.part(&PartId::new(path)?).map(drop)
            }
        };
        let (part, instance) = match &self.target {
            CaptureTarget::Path(path) => return check_path(path),
            CaptureTarget::Paths(paths) => return paths.iter().try_for_each(|p| check_path(p)),
            CaptureTarget::Snapshot(s) => (&s.part, &s.instance),
            CaptureTarget::Element(e) => (&e.part, &e.instance),
            CaptureTarget::Selector(s) => return scene.selector(s),
            CaptureTarget::Anchor(a) => return scene.anchor(a),
            CaptureTarget::Parts(ids) => {
                for p in ids {
                    scene.part(p)?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        scene.part(part)?;
        if let Some(id) = instance
            && &lookup(&scene.instances, id, "instance")?.part != part
        {
            return Err(invalid("wrong instance for capture target"));
        }
        Ok(())
    }
}

impl PatchRequest {
    pub fn parse_json(input: &str) -> Result<Self, PolykeelError> {
        let request: Self = wire::parse(input)?;
        request.validate_syntax()?;
        Ok(request)
    }

    /// Decode the object already parsed by a protocol envelope.
    pub fn from_value(v: serde_json::Value) -> Result<Self, PolykeelError> {
        let request: Self = wire::from_value(v)?;
        request.validate_syntax()?;
        Ok(request)
    }

    pub fn validate_syntax(&self) -> Result<(), PolykeelError> {
        if let Some(inspect) = &self.inspect {
            inspect.validate()?
        }
        for op in &self.ops {
            use PatchOp::*;
            match op {
                SetTransform { transform, .. } if transform == &TransformPatch::default() => {
                    return Err(invalid("empty set_transform"));
                }
                ReplaceNode { value, .. } => value.validate_shape()?,
                InsertModifier {
                    index,
                    before,
                    after,
                    ..
                }
                | MoveModifier {
                    index,
                    before,
                    after,
                    ..
                } => {
                    let n = usize::from(index.is_some())
                        + usize::from(before.is_some())
                        + usize::from(after.is_some());
                    if n > 1 || n == 0 && matches!(op, MoveModifier { .. }) {
                        return Err(invalid("invalid modifier position"));
                    }
                }
                ReplaceModifier {
                    modifier_id,
                    modifier,
                    ..
                } if modifier.id() != modifier_id => {
                    return Err(invalid("cannot rename a modifier"));
                }
                SetModifierParameter {
                    path,
                    value,
                    params,
                    ..
                } => match (path, value, params) {
                    (Some(_), Some(_), None) => {}
                    (None, None, Some(values)) if !values.is_empty() => {}
                    _ => return Err(invalid("use path and value or nonempty params")),
                },
                UvTransform {
                    scale: None,
                    offset: None,
                    rotate_deg: None,
                    flip_u: None,
                    flip_v: None,
                    ..
                } => return Err(invalid("empty uv_transform")),
                SetTexture { texture, .. } => texture.validate()?,
                CollapseModifiers {
                    confirm_destructive: false,
                    ..
                } => return Err(invalid("collapse needs explicit confirmation")),
                _ => {}
            }
            if let InsertModifier { part, modifier, .. } | ReplaceModifier { part, modifier, .. } =
                op
            {
                modifier.validate_syntax()?;
                let check = |target: &EditTarget| -> Result<(), PolykeelError> {
                    if !matches!(target, EditTarget::Selector(_))
                        && target.single_part(self.base_revision)? != part
                    {
                        return Err(invalid("wrong edit target part"));
                    }
                    Ok(())
                };
                match modifier.as_ref() {
                    ModifierDef::SoftMove { target, .. } => check(target)?,
                    ModifierDef::MeshEdit { edits, .. } => {
                        for target in edits.iter().filter_map(MeshEdit::target) {
                            check(target)?
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Preflight ID dependencies only. The session owns snapshot resolution, guards and commit.
    pub fn validate_references(&self, scene: &SceneDocument) -> Result<(), PolykeelError> {
        self.validate_syntax()?;
        if self.scene_id != scene.scene_id {
            return Err(invalid("scene_id mismatch"));
        }
        let mut candidate = std::borrow::Cow::Borrowed(scene);
        for op in &self.ops {
            use PatchOp::*;
            match op {
                ReplaceNode { node, value, .. } => {
                    candidate
                        .to_mut()
                        .nodes
                        .insert(node.clone(), *value.clone());
                }
                AddPart { part, value, .. } => {
                    if candidate
                        .to_mut()
                        .parts
                        .insert(part.clone(), *value.clone())
                        .is_some()
                    {
                        return Err(invalid(format!("duplicate part {part}")));
                    }
                }
                RemovePart { part, .. } => {
                    candidate
                        .to_mut()
                        .parts
                        .remove(part)
                        .ok_or_else(|| invalid(format!("missing part {part}")))?;
                }
                SetTransform { part, .. }
                | DetachUv { part, .. }
                | UvProject { part, .. }
                | UvTransform { part, .. }
                | ResetUvTransform { part, .. }
                | ThawCheckpoint { part, .. } => {
                    candidate.part(part)?;
                }
                SetMaterial { part, material, .. } => {
                    candidate.part(part)?;
                    lookup(&candidate.materials, material, "material")?;
                }
                SetTexture {
                    material, texture, ..
                } => {
                    lookup(&candidate.materials, material, "material")?;
                    if let Some(id) = &texture.resource {
                        candidate.resource(id, ResourceKind::Texture)?;
                    }
                }
                AttachUv { part, resource, .. } => {
                    candidate.part(part)?;
                    candidate.resource(resource, ResourceKind::UvAttachment)?;
                }
                SetVariant { part, variant, .. } => {
                    part_mut(candidate.to_mut(), part)?.variant = Some(*variant);
                }
                SetLayer { layer, enabled, .. } => {
                    candidate
                        .to_mut()
                        .layers
                        .get_mut(layer)
                        .ok_or_else(|| invalid(format!("missing layer {layer}")))?
                        .enabled = *enabled;
                }
                // Resolving a placement requires the source files. The engine
                // checks these ops against the evolving transaction, in order.
                Override { .. }
                | ApplyOverride { .. }
                | RevertOverride { .. }
                | Unpack { .. }
                | UnpackAll { .. }
                | EditGroup { .. } => {}
                MakeUnique { name, target } | CreateVariant { name, target } => {
                    // Subsequent set_reference ops in this transaction can
                    // already place the newly declared root resource.
                    if !target.contains('/')
                        && candidate
                            .to_mut()
                            .resources
                            .insert(name.clone(), ResourceDef::prefab(name))
                            .is_some()
                    {
                        return Err(invalid(format!("duplicate resource {name}")));
                    }
                }
                SetReference {
                    reference, value, ..
                } => {
                    candidate
                        .to_mut()
                        .references
                        .insert(reference.clone(), value.clone());
                }
                RemoveReference { reference, .. } => {
                    candidate.to_mut().remove_reference(reference)?
                }
                SetCheck { check, value, .. } => {
                    candidate
                        .to_mut()
                        .checks
                        .insert(check.clone(), value.clone());
                }
                SetCamera { camera, value, .. } => {
                    candidate
                        .to_mut()
                        .cameras
                        .insert(camera.clone(), value.clone());
                }
                SetRelation {
                    relation, value, ..
                } => {
                    candidate
                        .to_mut()
                        .relations
                        .insert(relation.clone(), *value.clone());
                }
                RemoveRelation { relation, .. } => {
                    candidate
                        .to_mut()
                        .relations
                        .remove(relation)
                        .ok_or_else(|| invalid(format!("missing relation {relation}")))?;
                }
                SetAnchor {
                    part,
                    anchor,
                    value,
                    ..
                } => {
                    part_mut(candidate.to_mut(), part)?
                        .anchors
                        .insert(anchor.clone(), value.clone());
                }
                ReplaceAsset {
                    resource, value, ..
                } => {
                    lookup(&candidate.resources, resource, "resource")?;
                    candidate
                        .to_mut()
                        .resources
                        .insert(resource.clone(), value.clone());
                }
                SetParameter { parameter, .. } => {
                    lookup(&candidate.parameters, parameter, "parameter")?;
                }
                InsertModifier {
                    part,
                    modifier,
                    index,
                    before,
                    after,
                    ..
                } => {
                    let stack = stack_mut(candidate.to_mut(), part)?;
                    if stack.iter().any(|m| m.id() == modifier.id()) {
                        return Err(invalid("duplicate modifier id"));
                    }
                    insert(stack, *modifier.clone(), *index, before, after)?;
                }
                MoveModifier {
                    part,
                    modifier_id,
                    index,
                    before,
                    after,
                    ..
                } => {
                    let stack = stack_mut(candidate.to_mut(), part)?;
                    let m = stack.remove(position(stack, modifier_id)?);
                    insert(stack, m, *index, before, after)?;
                }
                FreezeModifiers { part, through, .. } | CollapseModifiers { part, through, .. } => {
                    position(candidate.part(part)?.active_modifiers(), through)?;
                }
                SetModifierEnabled {
                    part, modifier_id, ..
                }
                | SetMask {
                    part, modifier_id, ..
                } => {
                    position(candidate.part(part)?.active_modifiers(), modifier_id)?;
                }
                RemoveModifier {
                    part, modifier_id, ..
                }
                | SetModifierParameter {
                    part, modifier_id, ..
                }
                | ReplaceModifier {
                    part, modifier_id, ..
                } => {
                    let stack = stack_mut(candidate.to_mut(), part)?;
                    let i = position(stack, modifier_id)?;
                    match op {
                        RemoveModifier { .. } => {
                            stack.remove(i);
                        }
                        ReplaceModifier { modifier, .. } => stack[i] = *modifier.clone(),
                        SetModifierParameter {
                            path,
                            value,
                            params,
                            ..
                        } => {
                            let mut m = serde_json::to_value(&stack[i])
                                .map_err(|e| invalid(e.to_string()))?;
                            for (key, v) in path.iter().zip(value).chain(params.iter().flatten()) {
                                let name = serde_json::to_value(key).unwrap();
                                m[name.as_str().unwrap()] = v.clone();
                            }
                            stack[i] =
                                serde_json::from_value(m).map_err(|e| invalid(e.to_string()))?;
                        }
                        _ => {}
                    }
                }
            }
        }
        for id in self.validate.iter().flat_map(|v| v.checks.iter().flatten()) {
            lookup(&candidate.checks, id, "check")?;
        }
        if let Some(inspect) = &self.inspect {
            inspect.check_target(&candidate)?
        }
        candidate.validate_graph(Some(scene))
    }
}

impl SceneDocument {
    pub fn remove_reference(&mut self, id: &SceneInstanceId) -> Result<(), PolykeelError> {
        self.references
            .remove(id)
            .ok_or_else(|| invalid(format!("missing reference {id}")))?;
        for layer in self.layers.values_mut() {
            if let Some(ids) = &mut layer.references {
                ids.retain(|reference| reference != id);
            }
        }
        Ok(())
    }
}

fn part_mut<'a>(
    scene: &'a mut SceneDocument,
    id: &PartId,
) -> Result<&'a mut PartDef, PolykeelError> {
    scene
        .parts
        .get_mut(id)
        .ok_or_else(|| invalid(format!("missing part {id}")))
}
fn stack_mut<'a>(
    scene: &'a mut SceneDocument,
    id: &PartId,
) -> Result<&'a mut Vec<ModifierDef>, PolykeelError> {
    let p = part_mut(scene, id)?;
    Ok(p.variants
        .get_mut(&p.variant.unwrap_or(Variant::Default))
        .and_then(|v| v.modifiers.as_mut())
        .unwrap_or(&mut p.modifiers))
}
fn position(stack: &[ModifierDef], id: &ModifierId) -> Result<usize, PolykeelError> {
    stack
        .iter()
        .position(|m| m.id() == id)
        .ok_or_else(|| invalid(format!("missing modifier {id}")))
}
fn insert(
    stack: &mut Vec<ModifierDef>,
    item: ModifierDef,
    index: Option<u32>,
    before: &Option<ModifierId>,
    after: &Option<ModifierId>,
) -> Result<(), PolykeelError> {
    let i = match (index, before, after) {
        (Some(i), _, _) => i as usize,
        (_, Some(id), _) => position(stack, id)?,
        (_, _, Some(id)) => position(stack, id)? + 1,
        _ => stack.len(),
    };
    if i > stack.len() {
        return Err(invalid("modifier index out of range"));
    }
    stack.insert(i, item);
    Ok(())
}
