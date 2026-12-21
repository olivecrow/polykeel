use super::{Seen, VisibilityPass};
use crate::{HeadlessRenderer, Result, failed};
use std::{sync::mpsc, time::Duration};
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

pub(super) fn run(job: &VisibilityPass, renderer: &HeadlessRenderer) -> Result<Seen> {
    let device = &renderer.device;
    let queue = &renderer.queue;
    let info = renderer.adapter_info();
    let bytes = job.vertices.len() as u64 * 12;
    if bytes > device.limits().max_buffer_size {
        return Err(failed("visibility vertex data exceeds device limit"));
    }
    let oom = device.push_error_scope(ErrorFilter::OutOfMemory);
    let scope = device.push_error_scope(ErrorFilter::Validation);
    let result = submit(job, device, queue);
    let validation = pollster::block_on(scope.pop());
    let memory = pollster::block_on(oom.pop());
    if let Some(error) = validation.or(memory) {
        return Err(failed(error));
    }
    Ok(Seen {
        flags: result?,
        backend: "gpu".into(),
        adapter: format!("{:?} / {}", info.backend, info.name),
    })
}

fn submit(job: &VisibilityPass, d: &Device, q: &Queue) -> Result<Vec<u8>> {
    let n = job.resolution;
    let faces = job.vertices.len() / 3;
    let bytes = faces.div_ceil(32) as u64 * 4;
    let upload = |contents: &[u8]| {
        d.create_buffer_init(&BufferInitDescriptor {
            label: Some("Visibility inputs"),
            contents,
            usage: BufferUsages::VERTEX,
        })
    };
    let vertices = upload(bytemuck::cast_slice(&job.vertices));
    let views = upload(bytemuck::cast_slice(&job.views));
    let target = |format, usage| {
        d.create_texture(&TextureDescriptor {
            label: Some("Visibility target"),
            size: Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
    };
    let ids = target(
        TextureFormat::R32Uint,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
    );
    let depth = target(
        TextureFormat::Depth32Float,
        TextureUsages::RENDER_ATTACHMENT,
    );
    let shader = d.create_shader_module(ShaderModuleDescriptor {
        label: Some("Visibility IDs"),
        source: ShaderSource::Wgsl(include_str!("id.wgsl").into()),
    });
    let draw=d.create_render_pipeline(&RenderPipelineDescriptor{
        label:Some("Visibility depth"),layout:None,
        vertex:VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),
            buffers:&[
                Some(VertexBufferLayout{array_stride:12,step_mode:VertexStepMode::Vertex,attributes:&vertex_attr_array![0=>Float32x3]}),
                Some(VertexBufferLayout{array_stride:64,step_mode:VertexStepMode::Instance,attributes:&vertex_attr_array![1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4]})
            ]},
        primitive:PrimitiveState{cull_mode:if job.two_sided {None}else{Some(Face::Back)},..Default::default()},
        depth_stencil:Some(DepthStencilState{
            format:TextureFormat::Depth32Float,depth_write_enabled:Some(true),
            depth_compare:Some(CompareFunction::Greater),stencil:Default::default(),bias:Default::default(),
        }),
        fragment:Some(FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),
            targets:&[Some(ColorTargetState{format:TextureFormat::R32Uint,blend:None,write_mask:ColorWrites::ALL})]}),
        multisample:Default::default(),multiview_mask:None,cache:None,
    });
    let mark = d.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some("Visibility reduction"),
        layout: None,
        module: &shader,
        entry_point: Some("mark"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |size, usage| {
        d.create_buffer(&BufferDescriptor {
            label: Some("Visibility bitsets"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let used = job.masks.iter().fold(0u8, |a, &b| a | b);
    if used == 0 {
        return Err(failed("empty visibility views"));
    }
    let masks: Vec<u8> = (0..8).map(|i| 1 << i).filter(|b| used & b != 0).collect();
    let staging = buffer(
        bytes * masks.len() as u64,
        BufferUsages::MAP_READ | BufferUsages::COPY_DST,
    );
    let groups: Vec<_> = masks
        .iter()
        .map(|_| {
            let bits = buffer(bytes, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
            let group = d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &mark.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&ids),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: bits.as_entire_binding(),
                    },
                ],
            });
            (bits, group)
        })
        .collect();
    // Limit queued work and reuse the same two targets for all cameras.
    let mut enc = d.create_command_encoder(&Default::default());
    for i in 0..job.views.len() {
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &ids,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(0.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&draw);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_vertex_buffer(1, views.slice(..));
            pass.draw(0..job.vertices.len() as u32, i as u32..i as u32 + 1);
        }
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&mark);
            let group = (used & (job.masks[i] - 1)).count_ones() as usize;
            pass.set_bind_group(0, &groups[group].1, &[]);
            pass.dispatch_workgroups(n.div_ceil(8), n.div_ceil(8), 1);
        }
        if (i + 1) % 16 == 0 {
            q.submit([enc.finish()])
                .ok_or_else(|| failed("visibility submission failed"))?;
            enc = d.create_command_encoder(&Default::default());
        }
    }
    for (i, (bits, _)) in groups.iter().enumerate() {
        enc.copy_buffer_to_buffer(bits, 0, &staging, i as u64 * bytes, bytes);
    }
    let sub = q
        .submit([enc.finish()])
        .ok_or_else(|| failed("visibility readback submission failed"))?;
    let (tx, rx) = mpsc::channel();
    let slice = staging.slice(..);
    slice.map_async(MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(PollType::Wait {
        submission_index: Some(sub),
        timeout: Some(Duration::from_secs(90)),
    })
    .map_err(failed)?;
    rx.recv_timeout(Duration::from_secs(2))
        .map_err(failed)?
        .map_err(failed)?;
    let mapped = slice.get_mapped_range().map_err(failed)?;
    let words: &[u32] = bytemuck::cast_slice(&mapped);
    let stride = bytes as usize / 4;
    Ok((0..faces)
        .map(|i| {
            let test = |offset: usize| ((words[offset + i / 32] >> (i % 32)) & 1) as u8;
            masks
                .iter()
                .enumerate()
                .fold(0u8, |v, (j, &bit)| v | (test(j * stride) * bit))
        })
        .collect())
}
