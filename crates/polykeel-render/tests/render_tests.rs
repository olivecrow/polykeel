use image::{Rgba, RgbaImage};
use polykeel_core::{DQuat, DVec3, PartId, Transform3};
use polykeel_mesh::TriMesh;
use polykeel_render::*;
use std::{sync::Arc, time::Instant};

// Six quad grids projected onto a rounded box. Grid=1, radius=0 gives a
// 12-triangle occluder. Higher resolutions exercise smooth bevel normals.
fn block(half: DVec3, radius: f64, grid: u32) -> Arc<TriMesh> {
    let mut mesh = TriMesh::default();
    for (axis, u, v) in [
        (DVec3::Z, DVec3::X, DVec3::Y),
        (DVec3::X, DVec3::Y, DVec3::Z),
        (DVec3::Y, DVec3::Z, DVec3::X),
    ] {
        for sign in [1., -1.] {
            let offset = mesh.positions.len() as u32;
            let mut normals = Vec::new();
            let inner = half - DVec3::splat(radius);
            for j in 0..=grid {
                for i in 0..=grid {
                    let point = half
                        * (axis * sign
                            + u * sign * (2. * i as f64 / grid as f64 - 1.)
                            + v * (2. * j as f64 / grid as f64 - 1.));
                    let center = point.clamp(-inner, inner);
                    let normal = (point - center).try_normalize().unwrap_or(axis * sign);
                    mesh.positions.push(center + normal * radius);
                    normals.push(normal);
                }
            }
            for j in 0..grid {
                for i in 0..grid {
                    let a = j * (grid + 1) + i;
                    let b = a + 1;
                    let d = a + grid + 1;
                    for tri in [[a, b, d + 1], [a, d + 1, d]] {
                        mesh.indices.push(tri.map(|idx| idx + offset));
                        mesh.corner_normals
                            .extend(tri.map(|idx| normals[idx as usize]));
                    }
                    mesh.is_original_edge
                        .extend([[true, true, false], [false, true, true]]);
                }
            }
        }
    }
    Arc::new(mesh)
}

fn instance(id: &str, mesh: Arc<TriMesh>, translation: DVec3, color: [f32; 4]) -> RenderInstance {
    let mut bounds = mesh.compute_aabb().unwrap();
    bounds.min += translation;
    bounds.max += translation;
    RenderInstance {
        id: id.into(),
        part_id: PartId::new(id).unwrap(),
        mesh,
        control_mesh: None,
        transform: Transform3 {
            translation,
            ..Default::default()
        },
        world_aabb: bounds,
        material: RenderMaterial {
            base_color: color,
            ..Default::default()
        },
        part_color: color,
        vertex_weights: None,
        visible: true,
    }
}

fn window() -> RenderScene {
    RenderScene {
        instances: vec![instance(
            "window",
            block(DVec3::new(1., 0.75, 0.1), 0., 1),
            DVec3::ZERO,
            [0., 0.82, 0.14, 1.],
        )],
        ..Default::default()
    }
}

fn front() -> RenderConfig {
    RenderConfig {
        camera: CameraSpec {
            direction: CameraDirection::Front,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn decode(png: &[u8]) -> RgbaImage {
    image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .unwrap()
        .into_rgba8()
}

fn pixel(image: &RgbaImage) -> [u8; 4] {
    image.get_pixel(image.width() / 2, image.height() / 2).0
}

fn check_contrast(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) {
    let mut sum = 0.;
    let mut squared = 0.;
    let mut count = 0.;
    for j in (y..y + h).step_by(3) {
        for i in (x..x + w).step_by(3) {
            let p = img.get_pixel(i, j);
            let l = 0.21 * p[0] as f64 + 0.72 * p[1] as f64 + 0.07 * p[2] as f64;
            sum += l;
            squared += l * l;
            count += 1.;
        }
    }
    let variance = squared / count - (sum / count).powi(2);
    assert!(variance > 500., "flat image at {x},{y}: {variance}");
}

#[test]
fn presets_render_real_geometry() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let info = renderer.adapter_info();
    println!(
        "{:?} {} {} {}",
        info.backend, info.name, info.driver, info.driver_info
    );
    let scene = RenderScene {
        instances: vec![instance(
            "body",
            block(DVec3::new(1.4, 0.72, 0.57), 0.35, 24),
            DVec3::ZERO,
            [1.; 4],
        )],
        ..Default::default()
    };
    use CapturePreset::*;
    for (preset, dimensions) in [
        (Quick384, (384, 384)),
        (Vision512, (512, 512)),
        (Detail768, (768, 768)),
        (Custom(513, 293), (513, 293)),
        (Review1024, (1024, 1024)),
        (Sheet4, (1024, 1024)),
        (Showcase1080, (1920, 1080)),
    ] {
        let cfg = RenderConfig {
            preset,
            ..Default::default()
        };
        let capture = renderer.capture(&scene, &cfg).unwrap();
        let img = decode(&capture.png);
        assert_eq!(img.dimensions(), dimensions);
        assert_eq!(
            capture.samples,
            if renderer.supports_msaa4() {
                preset.samples()
            } else {
                1
            }
        );
        println!(
            "{preset:?} {}x MSAA, {} bytes {:?}",
            capture.samples,
            capture.png.len(),
            capture.warnings
        );
        check_contrast(&img, 0, 0, dimensions.0, dimensions.1);
        if preset == Sheet4 {
            let views = &capture.camera.views;
            assert_eq!(views.len(), 4);
            for (i, view) in views.iter().enumerate() {
                let x = i as u32 % 2 * 512;
                let y = i as u32 / 2 * 512;
                assert_eq!(view.viewport, [x, y, 512, 512]);
                assert_eq!(
                    view.projection,
                    if i < 3 {
                        Projection::Orthographic
                    } else {
                        Projection::Perspective
                    }
                );
                check_contrast(&img, x + 8, y + 8, 496, 453);
            }
            assert!(views[0].eye.z > 0. && views[1].eye.x < 0. && views[2].eye.y > 0.);
            assert_eq!(views[2].up, DVec3::NEG_Z);
        }
    }
}

#[test]
fn isolate_removes_occlusion_and_framing_before_submission() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let mut scene = window();
    let mut cfg = RenderConfig {
        mode: RenderMode::PartId,
        ..front()
    };
    let only = renderer.capture(&scene, &cfg).unwrap();
    scene.instances.push(instance(
        "awning",
        block(DVec3::new(2.2, 1.4, 0.3), 0., 1),
        DVec3::Z,
        [1., 0., 0., 1.],
    ));
    let blocked = renderer.capture(&scene, &cfg).unwrap();
    assert_eq!(pixel(&decode(&blocked.png)), [255, 0, 0, 255]);
    cfg.visibility = VisibilityFilter::Isolate(vec!["window".into()]);
    let isolated = renderer.capture(&scene, &cfg).unwrap();
    assert_eq!(isolated.drawn_instances, ["window"]);
    assert_eq!(only.camera, isolated.camera);
    assert_eq!(only.png, isolated.png);
    assert!(pixel(&decode(&isolated.png))[1] > 200);
    cfg.visibility = VisibilityFilter::Hide(vec!["awning".into()]);
    assert_eq!(renderer.capture(&scene, &cfg).unwrap().png, only.png);
    cfg.visibility = VisibilityFilter::Ghost {
        targets: vec!["window".into()],
        context_alpha: 0.3,
    };
    assert_eq!(renderer.capture(&scene, &cfg).unwrap().png, only.png);
    cfg.mode = RenderMode::Clay;
    let ghost = renderer.capture(&scene, &cfg).unwrap();
    assert_eq!(ghost.drawn_instances.len(), 2);
    assert_eq!(ghost.camera, only.camera);
    cfg.visibility = VisibilityFilter::Isolate(vec!["missing".into()]);
    assert!(renderer.capture(&scene, &cfg).is_err());
}

#[test]
fn warm_quick384() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let mesh = block(DVec3::new(1.4, 0.72, 0.57), 0.35, 68);
    let triangles = mesh.indices.len();
    let hash = mesh.geometry_hash().unwrap();
    let scene = RenderScene {
        instances: vec![instance("body", mesh, DVec3::ZERO, [1.; 4])],
        ..Default::default()
    };
    let cfg = RenderConfig {
        visibility: VisibilityFilter::Isolate(vec!["body".into()]),
        ..Default::default()
    };
    for _ in 0..5 {
        renderer.capture(&scene, &cfg).unwrap();
    }
    let n = if cfg!(debug_assertions) { 10 } else { 100 };
    let mut samples = Vec::with_capacity(n);
    let mut bytes = 0;
    for _ in 0..n {
        let now = Instant::now();
        let frame = renderer.capture(&scene, &cfg).unwrap();
        samples.push(now.elapsed());
        bytes = frame.png.len();
    }
    samples.sort_unstable();
    let info = renderer.adapter_info();
    println!(
        "quick384 {:?} {} {} | tris={triangles} {hash} | draw through PNG {bytes} bytes, warmup=5 n={n} p50={:.3?} p95={:.3?}",
        info.backend,
        info.name,
        info.driver_info,
        samples[n / 2 - 1],
        samples[(n * 95).div_ceil(100) - 1]
    );
}

// Each test owns its own asset, even when cargo runs tests concurrently.
struct ImageFile(std::path::PathBuf);
impl ImageFile {
    fn new(name: &str) -> Self {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(format!("tmp-{name}-{}.png", std::process::id()));
        std::fs::File::create_new(&path).unwrap();
        Self(path)
    }
    fn solid(&self, rgba: [u8; 4]) {
        RgbaImage::from_pixel(8, 8, Rgba(rgba))
            .save(&self.0)
            .unwrap();
    }
}
impl Drop for ImageFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn minified_stripes_match_linear_half_gray_across_texel_shifts() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let file = ImageFile::new("mip-stripes");
    RgbaImage::from_fn(513, 257, |x, _| {
        let v = if x % 2 == 0 { 0u8 } else { 255 };
        Rgba([v, v, v, 255])
    })
    .save(&file.0)
    .unwrap();
    let cfg = RenderConfig {
        preset: CapturePreset::Custom(96, 96),
        style: RenderStyle::TexturedLit,
        ..front()
    };
    let mut scene = window();
    // Compare under identical lighting and tone mapping.
    scene.instances[0].material.base_color = [0.5, 0.5, 0.5, 1.];
    let gray = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    for shift in [0., 0.5, 1.] {
        scene.instances[0].material = RenderMaterial {
            albedo_texture: Some(file.0.clone()),
            uv_offset: [shift / 513., 0.],
            ..Default::default()
        };
        let image = decode(&renderer.capture(&scene, &cfg).unwrap().png);
        for y in 36..60 {
            for x in 28..68 {
                let actual = image.get_pixel(x, y)[0];
                let expected = gray.get_pixel(x, y)[0];
                assert!(
                    actual.abs_diff(expected) <= 3,
                    "shift {shift}, ({x}, {y}): {actual} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn textured_wire_polygon_mask_reload_and_recovery() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let texture = ImageFile::new("albedo");
    texture.solid([10, 27, 245, 255]);
    let mut scene = window();
    scene.instances[0].material = RenderMaterial {
        albedo_texture: Some(texture.0.clone()),
        preview_projection: PreviewProjection::LocalBox,
        ..Default::default()
    };
    let mut cfg = RenderConfig {
        style: RenderStyle::TexturedWire,
        wire: WireConfig {
            color: [1., 176. / 255., 32. / 255., 1.],
            width_px: 4.,
            ..Default::default()
        },
        ..front()
    };
    let polygon = renderer.capture(&scene, &cfg).unwrap();
    let img = decode(&polygon.png);
    let orange = |p: [u8; 4]| p[0] > 249 && p[1].abs_diff(176) < 4 && p[2].abs_diff(32) < 4;
    let center = pixel(&img);
    assert!(center[2] > 160 && center[2] > center[0] + 80, "{center:?}");
    assert!(img.pixels().filter(|p| orange(p.0)).count() > 800);
    cfg.wire.scope = WireScope::Triangle;
    let triangle = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    assert!(orange(pixel(&triangle)), "diagonal {:?}", pixel(&triangle));
    cfg.wire.scope = WireScope::Polygon;
    // Change both length and timestamp, including on coarse file systems.
    RgbaImage::from_pixel(17, 7, Rgba([245u8, 16, 11, 255]))
        .save(&texture.0)
        .unwrap();
    let reload = renderer.capture(&scene, &cfg).unwrap();
    let center = pixel(&decode(&reload.png));
    assert!(center[0] > center[2] + 80);
    std::fs::write(&texture.0, b"truncated").unwrap();
    let last = renderer.capture(&scene, &cfg).unwrap();
    assert_eq!(last.png, reload.png);
    assert!(last.warnings[0].contains("blake3:"));
    texture.solid([10, 27, 245, 255]);
    renderer.reload_texture(&texture.0);
    assert_eq!(renderer.capture(&scene, &cfg).unwrap().png, polygon.png);
}

#[test]
fn reference_layers_compare_without_changing_model_passes() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let file = ImageFile::new("ref");
    file.solid([234, 19, 81, 255]);
    let mut scene = window();
    let mut cfg = front();
    let clean = renderer.capture(&scene, &cfg).unwrap();
    let clean_center = pixel(&decode(&clean.png));
    let plane = |z, depth_mode| RenderRefImage::WorldPlane {
        id: "guide".into(),
        path: file.0.clone(),
        position: DVec3::Z * z,
        rotation: DQuat::from_rotation_z(0.3),
        width: 0.8,
        height: 0.7,
        opacity: 1.,
        depth_mode,
    };
    for (z, depth, visible) in [
        (0.5, DepthMode::Behind, false),
        (-0.5, DepthMode::InScene, false),
        (0.5, DepthMode::InScene, true),
        (-0.5, DepthMode::Overlay, true),
    ] {
        scene.ref_images = vec![plane(z, depth)];
        let frame = renderer.capture(&scene, &cfg).unwrap();
        assert_eq!(clean.camera, frame.camera);
        let img = decode(&frame.png);
        assert_eq!(
            pixel(&img),
            if visible {
                [234, 19, 81, 255]
            } else {
                clean_center
            }
        );
        assert_eq!(img.get_pixel(40, 40), decode(&clean.png).get_pixel(40, 40));
    }
    let overlay = |depth_mode, blend, fit, opacity| RenderRefImage::CameraOverlay {
        id: "photo".into(),
        path: file.0.clone(),
        opacity,
        blend,
        depth_mode,
        fit,
    };
    scene.ref_images = vec![overlay(
        DepthMode::Behind,
        BlendMode::Alpha,
        ImageFit::Cover,
        1.,
    )];
    let behind = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    assert_eq!(pixel(&behind), clean_center);
    assert_eq!(behind.get_pixel(10, 10).0, [234, 19, 81, 255]);
    scene.ref_images = vec![overlay(
        DepthMode::Overlay,
        BlendMode::Alpha,
        ImageFit::Contain,
        0.5,
    )];
    let alpha = pixel(&decode(&renderer.capture(&scene, &cfg).unwrap().png));
    assert!(alpha[1] < clean_center[1] && alpha[1] > 19);
    scene.ref_images = vec![
        plane(0.4, DepthMode::InScene),
        overlay(
            DepthMode::Overlay,
            BlendMode::Difference,
            ImageFit::Stretch,
            1.,
        ),
    ];
    let difference = pixel(&decode(&renderer.capture(&scene, &cfg).unwrap().png));
    assert!(difference[..3].iter().all(|&c| c < 5), "{difference:?}");
    RgbaImage::from_fn(32, 16, |x, _| {
        if x < 16 {
            Rgba([0u8, 0, 0, 255])
        } else {
            Rgba([255, 255, 255, 255])
        }
    })
    .save(&file.0)
    .unwrap();
    scene.ref_images = vec![overlay(
        DepthMode::Overlay,
        BlendMode::Outline,
        ImageFit::Contain,
        1.,
    )];
    let outline = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    assert_ne!(pixel(&outline), clean_center);
    assert_eq!(
        outline.get_pixel(101, 192),
        decode(&clean.png).get_pixel(101, 192)
    );
    for mode in [RenderMode::Depth, RenderMode::PartId] {
        cfg.mode = mode;
        let baseline = renderer.capture(&window(), &cfg).unwrap();
        scene.ref_images.push(plane(0.6, DepthMode::Overlay));
        assert_eq!(renderer.capture(&scene, &cfg).unwrap().png, baseline.png);
    }
}

#[test]
fn snapshot_diff_diagnostics_and_validation() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let mut scene = window();
    let obj = &mut scene.instances[0];
    obj.control_mesh = Some(block(DVec3::new(0.72, 0.46, 0.1), 0., 1));
    obj.vertex_weights = Some(
        obj.mesh
            .positions
            .iter()
            .map(|p| (p.x * 0.5 + 0.5) as f32)
            .collect(),
    );
    let mut cfg = front();
    let base = renderer.capture(&scene, &cfg).unwrap();
    cfg.camera.locked = Some(base.camera.clone());
    cfg.camera.direction = CameraDirection::Back;
    let replay = renderer.capture(&scene, &cfg).unwrap();
    assert_eq!(base.png, replay.png);
    let zero = decode(&diff_images(&base.png, &replay.png).unwrap());
    assert!(zero.pixels().all(|p| p.0 == [0, 0, 0, 255]));
    let empty = renderer.capture(&RenderScene::default(), &cfg).unwrap();
    assert_eq!(base.camera, empty.camera);
    assert!(pixel(&decode(&diff_images(&base.png, &empty.png).unwrap()))[0] > 50);
    let mut outputs = std::collections::HashSet::new();
    for mode in [
        RenderMode::Clay,
        RenderMode::Wireframe,
        RenderMode::ControlCage,
        RenderMode::FaceNormal,
        RenderMode::HardEdge,
        RenderMode::CreaseMask,
        RenderMode::PartId,
        RenderMode::Depth,
        RenderMode::XRay,
        RenderMode::MaterialPreview,
        RenderMode::ErrorOverlay,
    ] {
        cfg.mode = mode;
        if mode == RenderMode::ErrorOverlay {
            scene.overlays.push(polykeel_core::OverlayDto::Point {
                position: DVec3::ZERO,
                color: [1., 0., 0., 1.],
            });
            cfg.highlight_vertices.push(DVec3::X * 0.25);
            cfg.highlight_edges.push((DVec3::X * 0.25, DVec3::Y * 0.35));
        }
        let output = renderer.capture(&scene, &cfg).unwrap();
        let img = decode(&output.png);
        if mode == RenderMode::FaceNormal {
            assert!(pixel(&img)[0].abs_diff(128) <= 1 && pixel(&img)[2] == 255);
        }
        if mode == RenderMode::CreaseMask {
            assert!(img[(35, 192)][2] > img[(35, 192)][0]);
            assert!(img[(349, 192)][0] > img[(349, 192)][2]);
        }
        if mode == RenderMode::ErrorOverlay {
            assert!(pixel(&img)[0] > 225);
        }
        assert!(
            outputs.insert(output.png),
            "{mode:?} duplicates a different mode"
        );
    }
    cfg.preset = CapturePreset::Vision512;
    assert!(renderer.capture(&scene, &cfg).is_err());
    cfg.camera.locked = None;
    cfg.camera.direction = CameraDirection::Custom(DVec3::ZERO);
    assert!(renderer.capture(&scene, &cfg).is_err());
    assert!(
        renderer
            .capture(
                &scene,
                &RenderConfig {
                    preset: CapturePreset::Custom(0, 513),
                    ..front()
                }
            )
            .is_err()
    );
}

#[test]
fn rounded_controls_and_showcase() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let graphite = [0.026, 0.037, 0.055, 1.];
    let shell = [0.51, 0.59, 0.67, 1.];
    let grip = block(DVec3::new(0.36, 0.73, 0.32), 0.31, 28);
    let button = block(DVec3::new(0.092, 0.092, 0.09), 0.089, 12);
    let mut scene = RenderScene::default();
    scene.instances.push(instance(
        "shell",
        block(DVec3::new(1.35, 0.49, 0.295), 0.29, 32),
        DVec3::ZERO,
        shell,
    ));
    for (id, x) in [("left", -1.), ("right", 1.)] {
        scene
            .instances
            .push(instance(id, grip.clone(), DVec3::new(x, -0.24, 0.), shell));
    }
    for (id, x, y, c) in [
        ("a", 0.95, -0.17, [0.04, 0.53, 0.40, 1.]),
        ("b", 1.14, 0.02, [0.8, 0.12, 0.05, 1.]),
        ("c", 0.76, 0.02, [0.025, 0.32, 0.82, 1.]),
        ("d", 0.95, 0.21, [0.99, 0.47, 0.025, 1.]),
    ] {
        scene
            .instances
            .push(instance(id, button.clone(), DVec3::new(x, y, 0.32), c));
    }
    for (id, x, y) in [("horizontal", 0.23, 0.075), ("vertical", 0.075, 0.23)] {
        scene.instances.push(instance(
            id,
            block(DVec3::new(x, y, 0.06), 0.035, 12),
            DVec3::new(-0.94, 0.02, 0.34),
            graphite,
        ));
    }
    let stick = block(DVec3::new(0.15, 0.15, 0.15), 0.15, 18);
    for (id, x) in [("stick_l", -0.43), ("stick_r", 0.43)] {
        scene.instances.push(instance(
            id,
            stick.clone(),
            DVec3::new(x, -0.16, 0.32),
            graphite,
        ));
    }
    let mut cfg = RenderConfig {
        camera: CameraSpec {
            direction: CameraDirection::Custom(DVec3::new(-0.36, 0.43, 1.)),
            ..Default::default()
        },
        ..Default::default()
    };
    for preset in [
        CapturePreset::Quick384,
        CapturePreset::Sheet4,
        CapturePreset::Showcase1080,
    ] {
        cfg.preset = preset;
        if preset == CapturePreset::Showcase1080 {
            cfg.style = RenderStyle::TexturedLit;
            scene.overlays.push(polykeel_core::OverlayDto::Text {
                position: glam::DVec2::ZERO,
                text: "hidden".into(),
                color: [1.; 4],
            });
        }
        let output = renderer.capture(&scene, &cfg).unwrap();
        let img = decode(&output.png);
        check_contrast(&img, 0, 0, output.width, output.height);
        assert!(!output.warnings.iter().any(|w| w.contains("font")));
    }
}

#[test]
fn projection_is_shader_only_and_authored_uv_wins() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let mut scene = window();
    let cfg = RenderConfig {
        style: RenderStyle::TexturedLit,
        ..front()
    };
    let mesh = scene.instances[0].mesh.clone();
    let original = mesh.geometry_hash().unwrap();
    let capture = |gpu: &mut HeadlessRenderer, s: &RenderScene| gpu.capture(s, &cfg).unwrap().png;
    scene.instances[0].material.preview_projection = PreviewProjection::LocalBox;
    let local = capture(&mut renderer, &scene);
    {
        let obj = &mut scene.instances[0];
        obj.transform.translation = DVec3::X;
        obj.world_aabb.min += DVec3::X;
        obj.world_aabb.max += DVec3::X;
    }
    assert_eq!(local, capture(&mut renderer, &scene));
    scene.instances[0].material.preview_projection = PreviewProjection::WorldBox;
    assert_ne!(local, capture(&mut renderer, &scene));
    assert!(mesh.corner_uvs.is_empty());
    let tex = ImageFile::new("uv");
    RgbaImage::from_fn(8, 4, |x, _| {
        if x < 4 {
            Rgba([255u8, 5, 5, 255])
        } else {
            Rgba([5, 5, 255, 255])
        }
    })
    .save(&tex.0)
    .unwrap();
    let authored = vec![glam::DVec2::new(0.25, 0.5); mesh.indices.len() * 3];
    let obj = &mut scene.instances[0];
    Arc::make_mut(&mut obj.mesh)
        .corner_uvs
        .insert("uv0".into(), authored.clone());
    obj.material.albedo_texture = Some(tex.0.clone());
    obj.material.base_color = [1.; 4];
    let red = pixel(&decode(&capture(&mut renderer, &scene)));
    assert!(red[0] > red[2] + 80, "{red:?}");
    scene.instances[0].material.flip_u = true;
    let blue = pixel(&decode(&capture(&mut renderer, &scene)));
    assert!(blue[2] > blue[0] + 80, "{blue:?}");
    assert_eq!(scene.instances[0].mesh.corner_uvs["uv0"], authored);
    assert_eq!(scene.instances[0].mesh.geometry_hash().unwrap(), original);
}

#[test]
fn selected_wire_only_draws_matching_world_edges() {
    let mut renderer = HeadlessRenderer::new().unwrap();
    let scene = window();
    let mut cfg = RenderConfig {
        style: RenderStyle::Wireframe,
        wire: WireConfig {
            scope: WireScope::Selected,
            color: [1., 0., 0., 1.],
            width_px: 4.,
            ..Default::default()
        },
        highlight_edges: vec![(DVec3::new(-1., -0.75, 0.1), DVec3::new(1., 0.75, 0.1))],
        ..front()
    };
    let selected = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    assert_eq!(pixel(&selected), [255, 0, 0, 255]);
    cfg.highlight_edges.clear();
    let empty = decode(&renderer.capture(&scene, &cfg).unwrap().png);
    assert_ne!(pixel(&selected), pixel(&empty));
    assert_eq!(selected[(21, 192)], empty[(21, 192)]);
}
