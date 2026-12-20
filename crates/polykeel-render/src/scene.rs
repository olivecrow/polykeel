use polykeel_core::{Aabb3, DQuat, DVec3, OverlayDto, PartId, Transform3};
use polykeel_mesh::TriMesh;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum PreviewProjection {
    #[default]
    None,
    LocalBox,
    WorldBox,
}

#[derive(Clone, Debug)]
pub struct RenderMaterial {
    /// Linear RGBA multiplier, applied before lighting.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub albedo_texture: Option<PathBuf>,
    pub normal_texture: Option<PathBuf>,
    pub roughness_texture: Option<PathBuf>,
    pub metallic_texture: Option<PathBuf>,
    pub ao_texture: Option<PathBuf>,
    pub smoothness_map: bool,
    pub invert_normal_y: bool,
    /// Roughness (or smoothness), metallic, AO. Each selects R/G/B/A.
    pub scalar_channels: [u8; 3],
    pub preview_projection: PreviewProjection,
    pub preview_tile_size: [f32; 2],
    pub uv_scale: [f32; 2],
    pub uv_offset: [f32; 2],
    pub uv_rotate_deg: f32,
    pub flip_u: bool,
    pub flip_v: bool,
}

impl Default for RenderMaterial {
    fn default() -> Self {
        Self {
            base_color: [1.; 4],
            metallic: 0.,
            roughness: 0.47,
            emissive: [0.; 3],
            albedo_texture: None,
            normal_texture: None,
            roughness_texture: None,
            metallic_texture: None,
            ao_texture: None,
            smoothness_map: false,
            invert_normal_y: false,
            scalar_channels: [0; 3],
            preview_projection: PreviewProjection::None,
            preview_tile_size: [1.; 2],
            uv_scale: [1.; 2],
            uv_offset: [0.; 2],
            uv_rotate_deg: 0.,
            flip_u: false,
            flip_v: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderInstance {
    pub id: String,
    pub part_id: PartId,
    pub mesh: Arc<TriMesh>,
    pub control_mesh: Option<Arc<TriMesh>>,
    pub transform: Transform3,
    pub world_aabb: Aabb3,
    pub material: RenderMaterial,
    /// Display sRGB color assigned by the engine for the PartId pass.
    pub part_color: [f32; 4],
    pub vertex_weights: Option<Vec<f32>>,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthMode {
    Behind,
    InScene,
    Overlay,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    Alpha,
    Difference,
    Outline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    Contain,
    Cover,
    Stretch,
}

#[derive(Clone, Debug)]
pub enum RenderRefImage {
    WorldPlane {
        id: String,
        path: PathBuf,
        position: DVec3,
        rotation: DQuat,
        width: f64,
        height: f64,
        opacity: f32,
        depth_mode: DepthMode,
    },
    CameraOverlay {
        id: String,
        path: PathBuf,
        opacity: f32,
        blend: BlendMode,
        /// Only Behind and Overlay are valid for camera images.
        depth_mode: DepthMode,
        fit: ImageFit,
    },
}

#[derive(Clone, Debug, Default)]
pub struct RenderScene {
    pub instances: Vec<RenderInstance>,
    pub ref_images: Vec<RenderRefImage>,
    pub overlays: Vec<OverlayDto>,
}
