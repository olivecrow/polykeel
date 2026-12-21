use polykeel_core::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CapturePreset {
    #[default]
    Quick384,
    Vision512,
    Detail768,
    Review1024,
    Showcase1080,
    Sheet4,
    Custom(u32, u32),
}
impl CapturePreset {
    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Quick384 => (384, 384),
            Self::Vision512 => (512, 512),
            Self::Detail768 => (768, 768),
            Self::Review1024 | Self::Sheet4 => (1024, 1024),
            Self::Showcase1080 => (1920, 1080),
            Self::Custom(w, h) => (w, h),
        }
    }
    pub fn samples(self) -> u32 {
        match self {
            Self::Review1024 | Self::Showcase1080 => 4,
            _ => 1,
        }
    }
}

// Discriminants correspond to the mode switch in shaders.wgsl.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum RenderMode {
    #[default]
    Clay = 0,
    MaterialPreview = 1,
    Wireframe = 2,
    ControlCage = 3,
    FaceNormal = 4,
    HardEdge = 5,
    CreaseMask = 6,
    PartId = 7,
    ErrorOverlay = 8,
    Depth = 9,
    XRay = 10,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderStyle {
    Wireframe,
    #[default]
    SimpleLit,
    TexturedLit,
    LitWire,
    TexturedWire,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WireScope {
    #[default]
    Polygon,
    Triangle,
    Selected,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireConfig {
    pub enabled: bool,
    /// Normalized display sRGB, e.g. [1., 176./255., 32./255., 1.] for #FFB020.
    pub color: [f32; 4],
    pub width_px: f32,
    pub opacity: f32,
    pub scope: WireScope,
}
impl Default for WireConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            color: [0.12, 0.17, 0.23, 1.],
            width_px: 1.5,
            opacity: 1.,
            scope: WireScope::Polygon,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum VisibilityFilter {
    #[default]
    Scene,
    Isolate(Vec<String>),
    Ghost {
        targets: Vec<String>,
        context_alpha: f32,
    },
    Hide(Vec<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CameraDirection {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
    #[default]
    IsoFR,
    IsoFL,
    IsoBR,
    IsoBL,
    Custom(DVec3),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Projection {
    #[default]
    Auto,
    Orthographic,
    Perspective,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraView {
    /// Retained on replay so the studio floor and lighting stay registered.
    pub frame_bounds: polykeel_core::Aabb3,
    /// Top-left x, y, width, height in physical pixels.
    pub viewport: [u32; 4],
    pub eye: DVec3,
    pub target: DVec3,
    pub up: DVec3,
    pub projection: Projection,
    pub view: DMat4,
    pub projection_matrix: DMat4,
    pub near: f64,
    pub far: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraSnapshot {
    /// One entry, or Front / Right / Top / IsoFR for Sheet4.
    pub views: Vec<CameraView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CameraSpec {
    pub direction: CameraDirection,
    pub distance: Option<f64>,
    pub projection: Projection,
    pub fov_deg: f64,
    pub ortho_height: Option<f64>,
    pub padding: f64,
    pub locked: Option<CameraSnapshot>,
}
impl Default for CameraSpec {
    fn default() -> Self {
        Self {
            direction: CameraDirection::default(),
            distance: None,
            projection: Projection::Auto,
            fov_deg: 40.,
            ortho_height: None,
            padding: 0.12,
            locked: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderConfig {
    pub preset: CapturePreset,
    pub mode: RenderMode,
    pub style: RenderStyle,
    pub wire: WireConfig,
    pub visibility: VisibilityFilter,
    pub camera: CameraSpec,
    /// Optional view center or subset to frame, retaining the full depth range.
    pub target: Option<DVec3>,
    pub focus: Option<polykeel_core::Aabb3>,
    /// Camera-space direction from the subject to the studio key.
    pub key_light: Option<DVec3>,
    pub monochrome: bool,
    pub corner_normals: bool,
    /// World-space positions resolved by the engine for this snapshot.
    pub highlight_vertices: Vec<DVec3>,
    pub highlight_edges: Vec<(DVec3, DVec3)>,
}

impl RenderConfig {
    pub(crate) fn light(&self) -> DVec3 {
        self.key_light
            .unwrap_or(DVec3::new(-0.74, 0.95, 0.64))
            .normalize()
    }

    pub(crate) fn studio_shadows(&self) -> bool {
        self.preset == CapturePreset::Showcase1080
            && matches!(
                self.effective_mode(),
                RenderMode::Clay | RenderMode::MaterialPreview
            )
    }

    pub(crate) fn effective_mode(&self) -> RenderMode {
        if self.mode != RenderMode::Clay {
            return self.mode;
        }
        match self.style {
            RenderStyle::Wireframe => RenderMode::Wireframe,
            RenderStyle::TexturedLit | RenderStyle::TexturedWire => RenderMode::MaterialPreview,
            _ => self.mode,
        }
    }

    pub(crate) fn show_wire(&self) -> bool {
        self.wire.enabled
            || matches!(self.style, RenderStyle::LitWire | RenderStyle::TexturedWire)
            || self.effective_mode() == RenderMode::Wireframe
    }
}
