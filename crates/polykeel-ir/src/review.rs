//! Review revisions and images are independent from scene changes.
use crate::{
    Extensions,
    patch::ArtifactRef,
    scene::{CameraDef, Projection, TileSize},
    wire,
};
use polykeel_core::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
choices! {
    PlaneDepth { Behind, InScene, Overlay }
    OverlayFit { Contain, Cover, Stretch }
    Blend { Alpha, Difference, Outline }
    OverlayDepth { Behind, Overlay }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewState {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    pub review_revision: ReviewRevision,
    pub reference_images: Vec<ReferenceImage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cameras: Option<BTreeMap<String, CameraDef>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPatchRequest {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    pub base_review_revision: ReviewRevision,
    #[serde(deserialize_with = "wire::text")]
    pub operation_id: String,
    #[serde(deserialize_with = "wire::min_items::<_, _, 1>")]
    pub ops: Vec<ReviewPatchOp>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

impl ReviewPatchRequest {
    pub fn parse_json(input: &str) -> Result<Self, PolykeelError> {
        wire::parse(input)
    }
}

fn changes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Box<ReferenceChanges>, D::Error> {
    use serde::de::Error;
    let value = serde_json::Value::deserialize(d)?;
    if value.as_object().is_none_or(|o| o.is_empty()) || wire::has_null(&value) {
        return Err(D::Error::custom(
            "expected a nonempty reference image update",
        ));
    }
    serde_json::from_value(value).map_err(D::Error::custom)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPatchResult {
    #[serde(deserialize_with = "wire::version")]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub scene_id: String,
    pub base_review_revision: ReviewRevision,
    #[serde(deserialize_with = "wire::text")]
    pub operation_id: String,
    pub applied: bool,
    pub new_review_revision: ReviewRevision,
    #[serde(deserialize_with = "wire::names")]
    pub reference_images: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<ArtifactRef>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewPatchOp {
    AddReferenceImage {
        image: Box<ReferenceImage>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    UpdateReferenceImage {
        #[serde(deserialize_with = "wire::id")]
        id: String,
        #[serde(deserialize_with = "changes")]
        changes: Box<ReferenceChanges>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    RemoveReferenceImage {
        #[serde(deserialize_with = "wire::id")]
        id: String,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    ClearReferenceImages {
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    AlignCamera {
        #[serde(deserialize_with = "wire::id")]
        camera: String,
        #[serde(deserialize_with = "wire::id")]
        reference_id: String,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReferenceImage {
    WorldPlane {
        #[serde(deserialize_with = "wire::id")]
        id: String,
        #[serde(deserialize_with = "wire::text")]
        uri: String,
        #[serde(deserialize_with = "wire::unit")]
        opacity: f64,
        enabled: bool,
        position: DVec3,
        #[serde(deserialize_with = "wire::rotation")]
        rotation_xyzw: DQuat,
        #[serde(deserialize_with = "wire::positive")]
        width: f64,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        height: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        preserve_aspect: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        flip_x: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        flip_y: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        double_sided: Option<bool>,
        #[serde(
            default,
            deserialize_with = "wire::opt_names",
            skip_serializing_if = "Option::is_none"
        )]
        cameras: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        align_part: Option<PartId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        align_anchor: Option<AnchorId>,
        depth_mode: PlaneDepth,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    CameraOverlay {
        #[serde(deserialize_with = "wire::id")]
        id: String,
        #[serde(deserialize_with = "wire::text")]
        uri: String,
        #[serde(deserialize_with = "wire::unit")]
        opacity: f64,
        enabled: bool,
        #[serde(deserialize_with = "wire::id")]
        camera: String,
        projection: Projection,
        #[serde(
            default,
            deserialize_with = "wire::opt_fov",
            skip_serializing_if = "Option::is_none"
        )]
        fov_deg: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_positive",
            skip_serializing_if = "Option::is_none"
        )]
        ortho_height: Option<f64>,
        fit: OverlayFit,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset_px: Option<DVec2>,
        #[serde(skip_serializing_if = "Option::is_none")]
        scale: Option<TileSize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rotation_deg: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        principal_point: Option<DVec2>,
        #[serde(
            default,
            deserialize_with = "wire::opt_crop",
            skip_serializing_if = "Option::is_none"
        )]
        crop: Option<[f64; 4]>,
        blend: Blend,
        depth_mode: OverlayDepth,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaneChanges {
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub uri: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unit",
        skip_serializing_if = "Option::is_none"
    )]
    pub opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<DVec3>,
    #[serde(
        default,
        deserialize_with = "wire::opt_rotation",
        skip_serializing_if = "Option::is_none"
    )]
    pub rotation_xyzw: Option<DQuat>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub width: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preserve_aspect: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flip_x: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flip_y: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_sided: Option<bool>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub cameras: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align_part: Option<PartId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align_anchor: Option<AnchorId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth_mode: Option<PlaneDepth>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayChanges {
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub uri: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_unit",
        skip_serializing_if = "Option::is_none"
    )]
    pub opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<OverlayFit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_px: Option<DVec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<TileSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principal_point: Option<DVec2>,
    #[serde(
        default,
        deserialize_with = "wire::opt_crop",
        skip_serializing_if = "Option::is_none"
    )]
    pub crop: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth_mode: Option<OverlayDepth>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReferenceChanges {
    Plane(PlaneChanges),
    Overlay(OverlayChanges),
}
