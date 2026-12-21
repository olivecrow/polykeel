use crate::{CameraView, Projection, Result, failed, geometry::Geometry};
use bytemuck::{Pod, Zeroable};
use polykeel_core::DMat4;
use std::{sync::mpsc, time::Duration};
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

pub const COLOR: TextureFormat = TextureFormat::Rgba8UnormSrgb;
pub const DEPTH: TextureFormat = TextureFormat::Depth32Float;

pub fn shader_source() -> String {
    // Specialize the shared WGSL at module creation. Use the UV gradients
    // computed before the divergent normal-map branch. Keep reference edge
    // detection at level zero so its offsets still measure source texels.
    let mut source = include_str!("shaders.wgsl").replace(
        "textureSampleLevel(albedo,smp,f.uv,0.)",
        "textureSample(albedo,smp,f.uv)",
    );
    for map in ["albedo", "normals", "roughness"] {
        source = source.replace(
            &format!("textureSampleLevel({map},smp,uv,0.)"),
            &format!("textureSampleGrad({map},smp,uv,du,dv)"),
        );
    }
    source
}

type Matrix = [[f32; 4]; 4];
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Uniforms {
    pub clip: Matrix,
    pub light_clip: Matrix,
    pub model: Matrix,
    pub normal: Matrix,
    pub model_view: Matrix,
    pub view: Matrix,
    pub base: [f32; 4],
    pub emissive_metal: [f32; 4],
    pub surface: [f32; 4], // roughness, opacity, orthographic, ghost
    pub uv_transform: [f32; 4],
    pub tile_rotate: [f32; 4],
    pub wire: [f32; 4],
    pub params: [f32; 4], // line width, opacity, near, far
    pub ground: [f32; 4],
    pub key_direction: [f32; 4],
    pub flags: [u32; 4], // mode, triangle scope, projection, texture bits
}

impl Uniforms {
    pub fn new(camera: &CameraView, model: DMat4, mode: u32) -> Self {
        let mat = |m: DMat4| m.as_mat4().to_cols_array_2d();
        Self {
            clip: mat(camera.vp() * model),
            model: mat(model),
            normal: mat(model.inverse().transpose()),
            model_view: mat(camera.view * model),
            view: mat(camera.view),
            flags: [mode, 0, 0, 0],
            surface: [
                0.47,
                1.,
                f32::from(camera.projection == Projection::Orthographic),
                0.,
            ],
            params: [0., 0., camera.near as f32, camera.far as f32],
            ..Self::zeroed()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Solid,
    ReadDepth,
    Overlay,
}

pub struct Draw {
    pub viewport: [u32; 4],
    pub pass: Pass,
    pub difference: bool,
    pub group: BindGroup,
    pub geometry: Geometry,
}

pub struct Pipelines {
    solid: RenderPipeline,
    read_depth: RenderPipeline,
    overlay: RenderPipeline,
    shadow: Option<RenderPipeline>,
    light_depth: TextureView,
    lighting: BindGroup,
}

pub fn layout(device: &Device) -> BindGroupLayout {
    let entry = |binding, ty| BindGroupLayoutEntry {
        binding,
        ty,
        visibility: ShaderStages::VERTEX_FRAGMENT,
        count: None,
    };
    let tex = BindingType::Texture {
        sample_type: TextureSampleType::Float { filterable: true },
        view_dimension: TextureViewDimension::D2,
        multisampled: false,
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("material bindings"),
        entries: &[
            entry(
                0,
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: BufferSize::new(size_of::<Uniforms>() as u64),
                },
            ),
            entry(1, BindingType::Sampler(SamplerBindingType::Filtering)),
            entry(2, tex),
            entry(3, tex),
            entry(4, tex),
            entry(5, tex),
            entry(6, tex),
            entry(7, tex),
        ],
    })
}

pub fn bind(
    device: &Device,
    layout: &BindGroupLayout,
    uniform: &Uniforms,
    sampler: &Sampler,
    textures: [&TextureView; 6],
) -> BindGroup {
    let buffer = device.create_buffer_init(&BufferInitDescriptor {
        label: Some("capture uniforms"),
        usage: BufferUsages::UNIFORM,
        contents: bytemuck::bytes_of(uniform),
    });
    let entry = |binding, resource| BindGroupEntry { binding, resource };
    let tex = |i: usize| entry(i as u32 + 2, BindingResource::TextureView(textures[i]));
    device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            entry(0, buffer.as_entire_binding()),
            entry(1, BindingResource::Sampler(sampler)),
            tex(0),
            tex(1),
            tex(2),
            tex(3),
            tex(4),
            tex(5),
        ],
    })
}

impl Pipelines {
    pub fn new(
        device: &Device,
        shader: &ShaderModule,
        bindings: &BindGroupLayout,
        count: u32,
        showcase: bool,
    ) -> Self {
        // The same material group supplies the vertex transform in the depth
        // pass. Only the color pass can sample the completed shadow map.
        let shadow = showcase.then(|| {
            let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(bindings)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("studio shadow"),
                layout: Some(&layout),
                vertex: VertexState {
                    module: shader,
                    entry_point: Some("shadow_vs"),
                    buffers: &[Some(Geometry::layout())],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                fragment: None,
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(CompareFunction::Less),
                    stencil: Default::default(),
                    bias: DepthBiasState {
                        constant: 2,
                        slope_scale: 2.,
                        clamp: 0.,
                    },
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let side = if showcase { 2048 } else { 1 };
        let light_depth = device
            .create_texture(&TextureDescriptor {
                label: Some("studio shadow map"),
                size: Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: DEPTH,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let comparison = device.create_sampler(&SamplerDescriptor {
            compare: Some(CompareFunction::LessEqual),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            ty,
            visibility: ShaderStages::FRAGMENT,
            count: None,
        };
        let lights = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(1, BindingType::Sampler(SamplerBindingType::Comparison)),
            ],
        });
        let lighting = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &lights,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&light_depth),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&comparison),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(bindings), Some(&lights)],
            immediate_size: 0,
        });
        let make = |kind: Pass| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("Polykeel offscreen"),
                layout: Some(&layout),
                vertex: VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    buffers: &[Some(Geometry::layout())],
                    compilation_options: Default::default(),
                },
                primitive: PrimitiveState::default(),
                fragment: Some(FragmentState {
                    module: shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format: COLOR,
                        blend: Some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(kind == Pass::Solid),
                    depth_compare: Some(if kind == Pass::Overlay {
                        CompareFunction::Always
                    } else {
                        CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: MultisampleState {
                    count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            solid: make(Pass::Solid),
            read_depth: make(Pass::ReadDepth),
            overlay: make(Pass::Overlay),
            shadow,
            light_depth,
            lighting,
        }
    }
}

pub struct Target {
    pub size: Extent3d,
    pub samples: u32,
    resolved: Texture,
    color: TextureView,
    resolve: Option<TextureView>,
    depth: TextureView,
    staging: Buffer,
    pitch: u32,
    previous: Option<Texture>,
}

impl Target {
    pub fn new(device: &Device, size: Extent3d, samples: u32) -> Self {
        let make = |format, sample_count, usage| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count,
                dimension: TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let attachment = TextureUsages::RENDER_ATTACHMENT;
        let resolved = make(COLOR, 1, attachment | TextureUsages::COPY_SRC);
        let single = resolved.create_view(&Default::default());
        let (color, resolve) = if samples > 1 {
            (
                make(COLOR, samples, attachment).create_view(&Default::default()),
                Some(single),
            )
        } else {
            (single, None)
        };
        let depth = make(DEPTH, samples, attachment).create_view(&Default::default());
        let pitch = (size.width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("aligned RGBA readback"),
            size: u64::from(pitch) * u64::from(size.height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            size,
            samples,
            resolved,
            color,
            resolve,
            depth,
            staging,
            pitch,
            previous: None,
        }
    }

    // Only Difference requires the color underneath the image as a shader input.
    pub fn previous_view(&mut self, device: &Device) -> TextureView {
        self.previous
            .get_or_insert_with(|| {
                device.create_texture(&TextureDescriptor {
                    label: Some("difference input"),
                    size: self.size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: COLOR,
                    usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
            })
            .create_view(&Default::default())
    }

    pub fn render(
        &self,
        device: &Device,
        queue: &Queue,
        pipelines: &Pipelines,
        draws: &[Draw],
    ) -> Result<Vec<u8>> {
        let mut encoder = device.create_command_encoder(&Default::default());
        if let Some(shadow) = &pipelines.shadow {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &pipelines.light_depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(shadow);
            for draw in draws.iter().filter(|d| d.pass == Pass::Solid) {
                pass.set_bind_group(0, &draw.group, &[]);
                pass.set_vertex_buffer(0, draw.geometry.buffer.slice(..));
                pass.draw(0..draw.geometry.count, 0..1);
            }
        }
        // Normally all viewports and all layers share one render pass.
        let mut start = 0;
        while start < draws.len() {
            if draws[start].difference {
                encoder.copy_texture_to_texture(
                    self.resolved.as_image_copy(),
                    self.previous.as_ref().unwrap().as_image_copy(),
                    self.size,
                );
            }
            let end = (start + 1..draws.len())
                .find(|&i| draws[i].difference)
                .unwrap_or(draws.len());
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &self.color,
                    depth_slice: None,
                    resolve_target: self.resolve.as_ref(),
                    ops: Operations {
                        load: if start == 0 {
                            LoadOp::Clear(Color::BLACK)
                        } else {
                            LoadOp::Load
                        },
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(Operations {
                        load: if start == 0 {
                            LoadOp::Clear(1.)
                        } else {
                            LoadOp::Load
                        },
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(1, &pipelines.lighting, &[]);
            for draw in &draws[start..end] {
                let [x, y, w, h] = draw.viewport;
                pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0., 1.);
                pass.set_scissor_rect(x, y, w, h);
                pass.set_pipeline(match draw.pass {
                    Pass::Solid => &pipelines.solid,
                    Pass::ReadDepth => &pipelines.read_depth,
                    Pass::Overlay => &pipelines.overlay,
                });
                pass.set_bind_group(0, &draw.group, &[]);
                pass.set_vertex_buffer(0, draw.geometry.buffer.slice(..));
                pass.draw(0..draw.geometry.count, 0..1);
            }
            start = end;
        }
        encoder.copy_texture_to_buffer(
            self.resolved.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &self.staging,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch),
                    rows_per_image: None,
                },
            },
            self.size,
        );
        let submission = queue
            .submit([encoder.finish()])
            .ok_or_else(|| failed("GPU submission failed"))?;
        let (tx, rx) = mpsc::channel();
        let slice = self.staging.slice(..);
        slice.map_async(MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device
            .poll(PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(failed)?;
        rx.recv_timeout(Duration::from_secs(1))
            .map_err(failed)?
            .map_err(failed)?;
        let row = self.size.width as usize * 4;
        let mut data = Vec::with_capacity(row * self.size.height as usize);
        {
            let mapped = slice.get_mapped_range().map_err(failed)?;
            for line in mapped.chunks_exact(self.pitch as usize) {
                data.extend_from_slice(&line[..row]);
            }
        }
        self.staging.unmap();
        Ok(data)
    }
}
