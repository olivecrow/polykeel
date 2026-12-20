use pollster::block_on;
use std::{
    io::Cursor,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};
use wgpu::*;

const SHADER: &str = r#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(v[i], 0, 1);
}
@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let x = u32(p.x);
    let y = u32(p.y);
    return vec4f(f32(y & 255u), f32(y >> 8u), f32(x & 255u), 255.) / 255.;
}
"#;

fn resources(device: &Device) -> [isize; 4] {
    let c = device.get_internal_counters().hal;
    [
        c.buffers.read(),
        c.textures.read(),
        c.texture_views.read(),
        c.render_pipelines.read(),
    ]
}

fn render(backend: Backends, width: u32) {
    let start = Instant::now();
    let instance = Instance::new(InstanceDescriptor {
        backends: backend,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let adapter = block_on(instance.request_adapter(&RequestAdapterOptions {
        compatible_surface: None,
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("offscreen adapter");
    let info = adapter.get_info();
    let (device, queue) =
        block_on(adapter.request_device(&DeviceDescriptor::default())).expect("device");
    let init = start.elapsed();
    let base = resources(&device);
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(SHADER.into()),
    });
    let format = TextureFormat::Rgba8Unorm;
    let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let size = Extent3d {
        width,
        height: width,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let row = width * 4;
    let pitch = row.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    assert_eq!(pitch, if width == 513 { 2304 } else { 1536 });
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(pitch * width),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut rgba = Vec::with_capacity((row * width) as usize);
    let mut png_bytes = Vec::new();
    let mut warm = Vec::with_capacity(100);
    let live = resources(&device);
    for frame in 0..=100 {
        let frame_start = Instant::now();
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            size,
        );
        let submission = queue
            .submit([encoder.finish()])
            .expect("GPU submission failed");
        let (tx, rx) = mpsc::channel();
        let slice = buffer.slice(..);
        slice.map_async(MapMode::Read, move |r| tx.send(r).unwrap());
        device
            .poll(PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(1)).unwrap().unwrap();
        rgba.clear();
        {
            let data = slice.get_mapped_range().unwrap();
            for line in data.chunks_exact(pitch as usize) {
                rgba.extend_from_slice(&line[..row as usize]);
            }
        }
        buffer.unmap();
        let readback = frame_start.elapsed();
        png_bytes.clear();
        let mut png = png::Encoder::new(&mut png_bytes, width, width);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_compression(png::Compression::Fastest);
        png.write_header().unwrap().write_image_data(&rgba).unwrap();
        let elapsed = frame_start.elapsed();
        if frame == 0 {
            println!(
                "B {:?} {} {width}x{width} row={row}/{pitch} cold={:.3?} init={init:.3?} draw+read={readback:.3?} png={:.3?} bytes={}",
                info.backend,
                info.name,
                start.elapsed(),
                elapsed - readback,
                png_bytes.len()
            );
        } else {
            warm.push(elapsed);
        }
        if frame == 0 || frame == 100 {
            let mut reader = png::Decoder::new(Cursor::new(&png_bytes))
                .read_info()
                .unwrap();
            let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
            let image = reader.next_frame(&mut decoded).unwrap();
            assert_eq!((image.width, image.height), (width, width));
            assert_eq!(decoded, rgba);
            for (y, line) in decoded.chunks_exact(row as usize).enumerate() {
                for x in [0, width as usize / 2, width as usize - 1] {
                    assert_eq!(
                        line[4 * x..4 * x + 4],
                        [y as u8, (y >> 8) as u8, x as u8, 255]
                    );
                }
            }
        }
    }
    let before_drop = resources(&device);
    let drop_start = Instant::now();
    drop((view, texture, buffer, pipeline, shader));
    assert!(instance.poll_all(true));
    let after = resources(&device);
    // The first submission can also retire a device-initialization buffer.
    assert!(
        after.iter().zip(base).all(|(&end, initial)| end <= initial),
        "{base:?} -> {live:?} -> {before_drop:?} -> {after:?}"
    );
    assert!(
        before_drop.iter().zip(after).all(|(&used, end)| used > end),
        "{before_drop:?} -> {after:?}"
    );
    drop((queue, device, adapter, instance));
    let drop_time = drop_start.elapsed();
    println!("B raw warm durations: {warm:?}");
    warm.sort_unstable();
    println!(
        "B warm n=100 p50={:.3?} p95={:.3?} counters={base:?}->{live:?}->{after:?} drop={drop_time:.3?}",
        warm[49], warm[94]
    );
}

#[test]
fn offscreen() {
    // Each cold sample starts with no wgpu instance or previously initialized device.
    if let Ok(case) = std::env::var("POLYKEEL_SPIKE_B") {
        let (api, width) = case.split_once('/').unwrap();
        let backend = match api {
            "dx12" => Backends::DX12,
            "metal" => Backends::METAL,
            "vulkan" => Backends::VULKAN,
            _ => panic!("Unknown backend {api}"),
        };
        render(backend, width.parse().unwrap());
        return;
    }
    for api in [
        #[cfg(windows)]
        "dx12",
        #[cfg(target_os = "macos")]
        "metal",
        #[cfg(not(target_os = "macos"))]
        "vulkan",
    ] {
        for width in [384, 513] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "offscreen", "--nocapture"])
                .env("POLYKEEL_SPIKE_B", format!("{api}/{width}"))
                .output()
                .unwrap();
            print!("{}", String::from_utf8_lossy(&output.stdout));
            assert!(
                output.status.success(),
                "{api}/{width}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
