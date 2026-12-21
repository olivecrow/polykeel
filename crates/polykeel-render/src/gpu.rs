use crate::{
    Result,
    camera::{self, Visible},
    config::*,
    encode_png, failed,
    geometry::{Geometry, MeshCache},
    overlay,
    pipeline::{self, Draw, Pass, Pipelines, Target, Uniforms},
    scene::*,
    texture::TextureCache,
};
use pollster::block_on;
use polykeel_core::{DMat4, DVec3};
use std::path::Path;
use wgpu::*;

#[derive(Clone, Debug)]
pub struct CaptureResult<P = Vec<u8>> {
    pub png: P,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub camera: CameraSnapshot,
    pub backend: Backend,
    pub drawn_instances: Vec<String>,
    pub warnings: Vec<String>,
}

/// A completed GPU readback. No device handle or mapped buffer is retained.
pub struct FramePixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}
impl FramePixels {
    pub fn encode(self) -> Result<Vec<u8>> {
        encode_png(self.width, self.height, &self.rgba)
    }
}

impl<P> CaptureResult<P> {
    pub fn split_png(self) -> (CaptureResult<()>, P) {
        self.map_parts(|png| ((), png))
    }
    pub fn map_png<T>(self, f: impl FnOnce(P) -> T) -> CaptureResult<T> {
        self.map_parts(|png| (f(png), ())).0
    }
    fn map_parts<T, U>(self, f: impl FnOnce(P) -> (T, U)) -> (CaptureResult<T>, U) {
        let (png, rest) = f(self.png);
        (
            CaptureResult {
                png,
                width: self.width,
                height: self.height,
                samples: self.samples,
                camera: self.camera,
                backend: self.backend,
                drawn_instances: self.drawn_instances,
                warnings: self.warnings,
            },
            rest,
        )
    }
}

pub struct HeadlessRenderer {
    info: AdapterInfo,
    fallback: Option<String>,
    msaa: bool,
    pub(crate) device: Device,
    pub(crate) queue: Queue,
    shader: ShaderModule,
    layout: BindGroupLayout,
    pipelines: [Option<Pipelines>; 3],
    target: Option<Target>,
    textures: TextureCache,
    meshes: MeshCache,
    quad: Geometry,
    font: Option<fontdue::Font>,
}

impl HeadlessRenderer {
    pub fn new() -> Result<Self> {
        Self::try_backends(&[
            #[cfg(target_os = "macos")]
            Backends::METAL,
            #[cfg(not(target_os = "macos"))]
            Backends::VULKAN,
            #[cfg(windows)]
            Backends::DX12,
        ])
    }

    fn try_backends(backends: &[Backends]) -> Result<Self> {
        let mut errors = Vec::new();
        for &backend in backends {
            if !Instance::enabled_backend_features().intersects(backend) {
                errors.push(format!("{backend:?} is not enabled"));
                continue;
            }
            let instance = Instance::new(InstanceDescriptor {
                backends: backend,
                ..InstanceDescriptor::new_without_display_handle()
            });
            let adapter = match block_on(instance.request_adapter(&RequestAdapterOptions {
                compatible_surface: None,
                power_preference: PowerPreference::HighPerformance,
                ..Default::default()
            })) {
                Ok(a) => a,
                Err(e) => {
                    errors.push(format!("{backend:?}: {e}"));
                    continue;
                }
            };
            let (device, queue) =
                match block_on(adapter.request_device(&DeviceDescriptor::default())) {
                    Ok(pair) => pair,
                    Err(e) => {
                        errors.push(format!("{backend:?}: {e}"));
                        continue;
                    }
                };
            let color = adapter.get_texture_format_features(pipeline::COLOR).flags;
            let depth = adapter.get_texture_format_features(pipeline::DEPTH).flags;
            let msaa = color.sample_count_supported(4)
                && depth.sample_count_supported(4)
                && color.contains(TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
            let scope = device.push_error_scope(ErrorFilter::Validation);
            let shader = device.create_shader_module(ShaderModuleDescriptor {
                label: Some("Polykeel studio"),
                source: ShaderSource::Wgsl(pipeline::shader_source().into()),
            });
            let layout = pipeline::layout(&device);
            if let Some(e) = block_on(scope.pop()) {
                let info = block_on(shader.get_compilation_info());
                errors.push(format!("{backend:?}: {e} {:?}", info.messages));
                continue;
            }
            return Ok(Self {
                info: adapter.get_info(),
                fallback: (!errors.is_empty()).then(|| errors.join(", ")),
                msaa,
                quad: Geometry::quad(&device),
                textures: TextureCache::new(&device, &queue),
                meshes: MeshCache::default(),
                device,
                queue,
                shader,
                layout,
                pipelines: [None, None, None],
                target: None,
                font: None,
            });
        }
        Err(failed(format!(
            "no offscreen device: {}",
            errors.join(", ")
        )))
    }

    pub fn adapter_info(&self) -> &AdapterInfo {
        &self.info
    }
    pub fn supports_msaa4(&self) -> bool {
        self.msaa
    }

    /// Recheck the content hash on next use even if file metadata is unchanged.
    pub fn reload_texture(&mut self, path: &Path) {
        self.textures.reload(path);
    }

    pub fn set_font(&mut self, bytes: &[u8]) -> Result<()> {
        self.font = Some(
            fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).map_err(failed)?,
        );
        Ok(())
    }

    pub fn capture(&mut self, scene: &RenderScene, cfg: &RenderConfig) -> Result<CaptureResult> {
        self.capture_with(scene, cfg, FramePixels::encode)
    }

    /// Schedule PNG compression separately from GPU submission for view lists.
    pub fn capture_with<P>(
        &mut self,
        scene: &RenderScene,
        cfg: &RenderConfig,
        encode: impl FnOnce(FramePixels) -> Result<P>,
    ) -> Result<CaptureResult<P>> {
        let (width, height) = cfg.preset.dimensions();
        let limits = self.device.limits();
        if width == 0
            || height == 0
            || width.max(height) > limits.max_texture_dimension_2d
            || u64::from((width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT))
                * u64::from(height)
                > limits.max_buffer_size
        {
            return Err(failed("invalid capture dimensions"));
        }
        if !cfg.wire.width_px.is_finite()
            || cfg.wire.width_px <= 0.
            || !(0.0..=1.0).contains(&cfg.wire.opacity)
            || !cfg.wire.color.iter().all(|v| (0.0..=1.0).contains(v))
        {
            return Err(failed("invalid wire settings"));
        }
        if !cfg.light().is_finite() {
            return Err(failed("key light must be a finite nonzero vector"));
        }
        let (mut list, bounds) = camera::draw_list(scene, cfg)?;
        let camera = camera::snapshot(cfg, bounds)?;
        let diagnostic = matches!(cfg.effective_mode(), RenderMode::PartId | RenderMode::Depth);
        if diagnostic {
            list.retain(|v| v.ghost.is_none());
        }
        let mut warnings: Vec<_> = self.fallback.iter().cloned().collect();
        for item in &list {
            let obj = item.instance;
            if cfg.effective_mode() == RenderMode::CreaseMask && obj.vertex_weights.is_none() {
                warnings.push(format!(
                    "{}: weights unavailable, showing neutral gray",
                    obj.id
                ));
            }
            if cfg.show_wire()
                && cfg.wire.scope == WireScope::Polygon
                && obj.mesh.is_original_edge.is_empty()
            {
                warnings.push(format!(
                    "{}: original edge information unavailable, showing triangles",
                    obj.id
                ));
            }
        }
        let samples = if cfg.preset.samples() == 4 && !self.msaa {
            warnings.push("4x color/depth resolve unsupported, using 1x".into());
            1
        } else {
            cfg.preset.samples()
        };
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let showcase = cfg.studio_shadows();
        let index = if showcase {
            2
        } else {
            usize::from(samples == 4)
        };
        if self.pipelines[index].is_none() {
            let scope = self.device.push_error_scope(ErrorFilter::Validation);
            let pipelines =
                Pipelines::new(&self.device, &self.shader, &self.layout, samples, showcase);
            if let Some(e) = block_on(scope.pop()) {
                return Err(failed(e));
            }
            self.pipelines[index] = Some(pipelines);
        }
        if self
            .target
            .as_ref()
            .is_none_or(|t| t.size != size || t.samples != samples)
        {
            self.target = Some(Target::new(&self.device, size, samples));
        }
        self.meshes.prune();
        self.textures.begin_frame();
        let mut draws = Vec::new();
        let mode = cfg.effective_mode();
        for view in &camera.views {
            draws.push(self.background(view, cfg));
            if !diagnostic {
                self.references(&mut draws, view, scene, true, &mut warnings)?;
            }
            // Opaque depth first, then translucent context from far to near.
            list.sort_by(|a, b| {
                let order = |v: &Visible| {
                    (
                        v.ghost.is_some(),
                        view.view.transform_point3(v.instance.world_aabb.center()).z,
                    )
                };
                let (ag, az) = order(a);
                let (bg, bz) = order(b);
                ag.cmp(&bg).then_with(|| az.total_cmp(&bz))
            });
            for visible in &list {
                draws.push(self.model(view, cfg, visible, false, &mut warnings)?);
            }
            if mode == RenderMode::ControlCage {
                for visible in &list {
                    if visible.instance.control_mesh.is_some() {
                        draws.push(self.model(view, cfg, visible, true, &mut warnings)?);
                    } else if view == &camera.views[0] {
                        warnings.push(format!("{}: control mesh unavailable", visible.instance.id));
                    }
                }
            }
            if !diagnostic {
                self.references(&mut draws, view, scene, false, &mut warnings)?;
            }
        }
        let result = self.target.as_ref().unwrap().render(
            &self.device,
            &self.queue,
            self.pipelines[index].as_ref().unwrap(),
            &draws,
        );
        if result.is_err() {
            self.target = None;
        }
        let mut pixels = result?;
        overlay::draw(
            &mut pixels,
            scene,
            cfg,
            &camera,
            self.font.as_ref(),
            &mut warnings,
        )?;
        let png = encode(FramePixels {
            width,
            height,
            rgba: pixels,
        })?;
        Ok(CaptureResult {
            png,
            width,
            height,
            samples,
            camera,
            backend: self.info.backend,
            drawn_instances: list.iter().map(|v| v.instance.id.clone()).collect(),
            warnings,
        })
    }

    pub fn render(&mut self, scene: &RenderScene, cfg: &RenderConfig) -> Result<CaptureResult> {
        self.capture(scene, cfg)
    }

    fn background(&self, view: &CameraView, cfg: &RenderConfig) -> Draw {
        let mut u = Uniforms::new(view, DMat4::IDENTITY, 11);
        let bounds = view.frame_bounds;
        if cfg.studio_shadows() {
            let origin = DMat4::from_translation(view.target);
            u.model_view = (view.vp() * origin).inverse().as_mat4().to_cols_array_2d();
            u.light_clip = (view.light_matrix(cfg.light()) * origin)
                .as_mat4()
                .to_cols_array_2d();
            u.base[0] = (bounds.min.y - view.target.y) as f32;
            u.flags[3] = 8;
        }
        u.clip = glam::Mat4::IDENTITY.to_cols_array_2d();
        u.flags[1] = u32::from(cfg.preset == CapturePreset::Showcase1080);
        u.flags[2] = cfg.effective_mode() as u32;
        let [_, _, w, h] = view.viewport;
        let foot = DVec3 {
            y: bounds.min.y,
            ..bounds.center()
        };
        if let Some(center) = view.project(foot) {
            let extent = bounds.size();
            let r = (0.46 * extent.x.hypot(extent.z) + 0.04 * extent.y) / view.frame_height();
            u.ground = [
                (center.x / w as f64) as f32,
                (center.y / h as f64) as f32,
                (r * h as f64 / w as f64) as f32,
                (r * (0.13 + view.up.z.abs() * 0.55)) as f32,
            ];
        }
        let group = pipeline::bind(
            &self.device,
            &self.layout,
            &u,
            &self.textures.clamp,
            [&self.textures.white; 6],
        );
        Draw {
            viewport: view.viewport,
            pass: Pass::Overlay,
            difference: false,
            group,
            geometry: self.quad.clone(),
        }
    }

    fn model(
        &mut self,
        view: &CameraView,
        cfg: &RenderConfig,
        visible: &Visible,
        cage: bool,
        warnings: &mut Vec<String>,
    ) -> Result<Draw> {
        let instance = visible.instance;
        let mut mode = cfg.effective_mode();
        let mesh = if cage {
            instance.control_mesh.as_ref().unwrap()
        } else {
            if mode == RenderMode::ControlCage
                || (mode == RenderMode::XRay
                    && visible.ghost.is_none()
                    && matches!(cfg.visibility, VisibilityFilter::Ghost { .. }))
            {
                mode = RenderMode::Clay;
            }
            &instance.mesh
        };
        let geometry = self
            .meshes
            .prepare(&self.device, instance, mesh, cfg, mode)?;
        let matrix = instance.transform.matrix()?;
        let mut u = Uniforms::new(view, matrix, mode as u32);
        if cfg.studio_shadows() {
            u.light_clip = (view.light_matrix(cfg.light()) * matrix)
                .as_mat4()
                .to_cols_array_2d();
            u.flags[3] |= 8;
        }
        u.key_direction = cfg.light().as_vec3().extend(0.).to_array();
        if cfg.corner_normals {
            u.flags[3] |= 128;
        }
        if cfg.monochrome {
            u.flags[3] |= 256;
        }
        u.wire = cfg.wire.color;
        u.params[0] = cfg.wire.width_px;
        u.params[1] = if cfg.show_wire()
            || matches!(
                mode,
                RenderMode::Wireframe | RenderMode::HardEdge | RenderMode::ControlCage
            ) {
            cfg.wire.opacity
        } else {
            0.
        };
        u.flags[1] =
            u32::from(cfg.wire.scope == WireScope::Triangle && mode != RenderMode::HardEdge);
        u.surface[1] = visible.ghost.unwrap_or(1.);
        u.surface[3] = f32::from(visible.ghost.is_some());
        let mut maps = std::array::from_fn::<_, 5, _>(|_| self.textures.white.clone());
        if mode == RenderMode::MaterialPreview {
            let m = &instance.material;
            if !m.preview_tile_size.iter().all(|v| v.is_finite() && *v > 0.)
                || !m.uv_rotate_deg.is_finite()
                || !m
                    .uv_scale
                    .iter()
                    .chain(&m.uv_offset)
                    .chain(&m.base_color)
                    .chain(&m.emissive)
                    .all(|v| v.is_finite())
                || !(0.0..=1.0).contains(&m.metallic)
                || !(0.0..=1.0).contains(&m.roughness)
            {
                return Err(failed("invalid material parameters"));
            }
            u.base = m.base_color;
            let [r, g, b] = m.emissive;
            u.emissive_metal = [r, g, b, m.metallic];
            u.surface[0] = m.roughness;
            let (sin, cos) = m.uv_rotate_deg.to_radians().sin_cos();
            u.uv_transform = [
                if m.flip_u {
                    -m.uv_scale[0]
                } else {
                    m.uv_scale[0]
                },
                if m.flip_v {
                    -m.uv_scale[1]
                } else {
                    m.uv_scale[1]
                },
                m.uv_offset[0],
                m.uv_offset[1],
            ];
            u.tile_rotate = [m.preview_tile_size[0], m.preview_tile_size[1], sin, cos];
            for (i, &c) in m.scalar_channels.iter().enumerate() {
                if c > 3 {
                    return Err(failed("invalid material map channel"));
                }
                u.flags[3] |= u32::from(c) << (10 + 2 * i);
            }
            if m.smoothness_map {
                u.flags[3] |= 64;
            }
            if m.invert_normal_y {
                u.flags[3] |= 512;
            }
            for (i, path) in [
                &m.albedo_texture,
                &m.normal_texture,
                &m.roughness_texture,
                &m.metallic_texture,
                &m.ao_texture,
            ]
            .into_iter()
            .enumerate()
            {
                if path.is_some() {
                    // Bit 3 is reserved for the shadow map.
                    u.flags[3] |= [1, 2, 4, 16, 32][i];
                    maps[i] = self.textures.get(
                        &self.device,
                        &self.queue,
                        path.as_deref(),
                        i == 0,
                        warnings,
                    )?;
                }
            }
            if mesh.corner_uvs.is_empty() {
                u.flags[2] = match m.preview_projection {
                    PreviewProjection::None if u.flags[3] & (1 | 2 | 4 | 16 | 32) == 0 => 0,
                    PreviewProjection::LocalBox | PreviewProjection::None => 1,
                    PreviewProjection::WorldBox => 2,
                };
            }
        } else if mode == RenderMode::PartId {
            u.base = instance.part_color;
        }
        let group = pipeline::bind(
            &self.device,
            &self.layout,
            &u,
            &self.textures.repeat,
            [
                &maps[0],
                &maps[1],
                &maps[2],
                &self.textures.white,
                &maps[3],
                &maps[4],
            ],
        );
        let pass = if cage {
            Pass::Overlay
        } else if visible.ghost.is_some()
            || matches!(mode, RenderMode::XRay | RenderMode::Wireframe)
            || (mode == RenderMode::MaterialPreview && u.base[3] < 1.)
        {
            Pass::ReadDepth
        } else {
            Pass::Solid
        };
        Ok(Draw {
            viewport: view.viewport,
            pass,
            difference: false,
            group,
            geometry,
        })
    }

    fn references(
        &mut self,
        draws: &mut Vec<Draw>,
        view: &CameraView,
        scene: &RenderScene,
        behind: bool,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        for reference in &scene.ref_images {
            let (path, opacity, depth) = match reference {
                RenderRefImage::WorldPlane {
                    path,
                    opacity,
                    depth_mode,
                    ..
                }
                | RenderRefImage::CameraOverlay {
                    path,
                    opacity,
                    depth_mode,
                    ..
                } => (path, *opacity, *depth_mode),
            };
            if behind != (depth == DepthMode::Behind) || opacity == 0. {
                continue;
            }
            if !(0.0..=1.0).contains(&opacity) {
                return Err(failed("invalid reference alpha"));
            }
            let image = self
                .textures
                .get(&self.device, &self.queue, Some(path), true, warnings)?;
            let mut u = match reference {
                RenderRefImage::WorldPlane {
                    position,
                    rotation,
                    width,
                    height,
                    ..
                } => {
                    if !(position.is_finite()
                        && rotation.is_normalized()
                        && *width > 0.
                        && *height > 0.
                        && width.is_finite()
                        && height.is_finite())
                    {
                        return Err(failed("invalid reference plane"));
                    }
                    let model = DMat4::from_scale_rotation_translation(
                        DVec3::new(width * 0.5, height * 0.5, 1.),
                        *rotation,
                        *position,
                    );
                    let mut u = Uniforms::new(view, model, 12);
                    u.flags[2] = u32::from(depth != DepthMode::InScene);
                    u
                }
                RenderRefImage::CameraOverlay { blend, fit, .. } => {
                    if depth == DepthMode::InScene {
                        return Err(failed("camera image cannot use InScene"));
                    }
                    let [_, _, w, h] = view.viewport;
                    let ratio = (image.texture().width() as f32 / image.texture().height() as f32)
                        * h as f32
                        / w as f32;
                    let (x, y) = match fit {
                        ImageFit::Contain => (ratio.min(1.), ratio.recip().min(1.)),
                        ImageFit::Cover => (ratio.max(1.), ratio.recip().max(1.)),
                        ImageFit::Stretch => (1., 1.),
                    };
                    let mut u = Uniforms::new(view, DMat4::IDENTITY, 13);
                    u.clip = glam::Mat4::from_scale(glam::Vec3::new(x, y, 1.)).to_cols_array_2d();
                    u.flags[1] = match blend {
                        BlendMode::Alpha => 0,
                        BlendMode::Difference => 1,
                        BlendMode::Outline => 2,
                    };
                    u
                }
            };
            u.surface[1] = opacity;
            let difference = u.flags[1] == 1;
            let previous = if difference {
                self.target.as_mut().unwrap().previous_view(&self.device)
            } else {
                self.textures.white.clone()
            };
            let group = pipeline::bind(
                &self.device,
                &self.layout,
                &u,
                &self.textures.clamp,
                [
                    &image,
                    &self.textures.white,
                    &self.textures.white,
                    &previous,
                    &self.textures.white,
                    &self.textures.white,
                ],
            );
            draws.push(Draw {
                viewport: view.viewport,
                pass: if depth == DepthMode::InScene {
                    Pass::ReadDepth
                } else {
                    Pass::Overlay
                },
                difference,
                group,
                geometry: self.quad.clone(),
            });
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[test]
fn dx12_fallback_smoke() {
    // Exercise the same fallback branch even on a machine with Vulkan.
    let mut renderer =
        HeadlessRenderer::try_backends(&[Backends::empty(), Backends::DX12]).unwrap();
    let capture = renderer
        .capture(&RenderScene::default(), &RenderConfig::default())
        .unwrap();
    assert_eq!(capture.backend, Backend::Dx12);
    assert!(capture.warnings[0].contains("not enabled"));
    assert_eq!(image::load_from_memory(&capture.png).unwrap().width(), 384);
}
