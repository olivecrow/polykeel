use polykeel_core::*;
use polykeel_io::*;
use polykeel_ir::*;
use polykeel_mesh::TriMesh;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!(
            "io 테스트 {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn part(id: &str, slot: &str) -> ExportMeshPart {
    let mesh = TriMesh {
        positions: vec![DVec3::ZERO, 2. * DVec3::X, DVec3::new(2., 1., 0.), DVec3::Y],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        corner_normals: vec![DVec3::Z; 6],
        corner_uvs: [(
            "uv0".to_owned(),
            vec![
                DVec2::ZERO,
                DVec2::X,
                DVec2::ONE,
                DVec2::new(0.25, 0.),
                DVec2::ONE,
                DVec2::Y,
            ],
        )]
        .into(),
        ..Default::default()
    };
    ExportMeshPart {
        part_id: PartId::new(id).unwrap(),
        node_id: NodeId::new(format!("{id}_node")).unwrap(),
        name: id.into(),
        geometry_hash: mesh.geometry_hash().unwrap(),
        topology_hash: mesh.topology_hash(),
        mesh,
        transform: Transform3::default(),
        material_name: slot.into(),
        materials: Default::default(),
        material: MaterialDef {
            base_color: Some([0.5, 0.25, 1., 0.75]),
            metallic: Some(0.25),
            roughness: Some(0.5),
            emissive: Some(DVec3::new(0.25, 0., 0.)),
            ..Default::default()
        },
        tags: vec!["panel".into()],
        anchors: Default::default(),
        supports: vec![],
        supported_parts: vec![],
        detail_tier: DetailTier::Detailed,
        variant: Variant::Default,
        uv_binding_status: UvBindingStatus::None,
        authored_uv_channels: vec!["uv0".into()],
        lod_suffix: Some("_LOD0".into()),
    }
}

fn request(dir: &Temp) -> ExportRequest {
    let mut a = part("A", "paint");
    let mut b = part("B", "glass");
    let image = dir.0.join("공유 텍스처.png");
    image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]))
        .save(&image)
        .unwrap();
    a.material.textures.insert(
        TextureSlot::Albedo,
        TextureBinding {
            uri: Some(image.to_str().unwrap().into()),
            uv_channel: Some("uv0".into()),
            extensions: [(
                "KHR_texture_transform".into(),
                json!({"offset":[0.5,0.25],"scale":[0.5,0.5]}),
            )]
            .into(),
            ..Default::default()
        },
    );
    a.transform = Transform3 {
        translation: DVec3::new(4., 2., 1.),
        rotation: DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
        scale: DVec3::new(2., 3., 1.),
    };
    b.transform.translation = DVec3::new(-4., 0., -1.);
    a.supports.push(b.part_id.clone());
    b.supported_parts.push(a.part_id.clone());
    ExportRequest {
        scene_id: "sample".into(),
        revision: Revision(9),
        input_hash: ContentHash::from_bytes(b"input"),
        preset: ExportPreset::Gltf,
        format: ExportFormat::Glb,
        axis_conversion: AxisConversion::Standard,
        pivot: PivotSpec::Named(Pivot::BoundsCenter),
        pivot_anchor_pos: None,
        embed_textures: true,
        output_dir: dir.0.join("out"),
        base_name: "asset".into(),
        parts: vec![a, b],
        diagnostics: vec![],
        checks_run: vec!["shape".into()],
        skipped_checks: vec![("contact".into(), "not requested".into())],
        cameras: vec![],
    }
}

fn bytes(path: impl AsRef<Path>) -> Vec<u8> {
    fs::read(path).unwrap()
}
fn json_file(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&bytes(path)).unwrap()
}
fn verify_outputs(req: &ExportRequest, result: &ExportBundleResult) {
    let build: BuildManifest = serde_json::from_slice(&bytes(&result.build_path)).unwrap();
    assert_eq!(build, result.manifest);
    assert_eq!(build.input_hash, req.input_hash);
    assert_eq!(build.status, BuildStatus::Completed);
    assert_eq!(result.build_path, req.output_dir.join("asset.build.json"));
    let mut listed = Vec::new();
    for output in build.outputs {
        let BuildOutput::Blake3 {
            path,
            bytes: len,
            blake3,
            ..
        } = output
        else {
            panic!()
        };
        assert!(Path::new(&path).is_relative());
        let file = req.output_dir.join(&path);
        let data = bytes(&file);
        assert_eq!(data.len() as u64, len);
        assert_eq!(
            ContentHash::from_bytes(&data).to_string(),
            format!("blake3:{blake3}")
        );
        listed.push(file);
    }
    assert!(!listed.contains(&result.build_path));
    for p in [
        &result.geometry_path,
        &result.meta_path,
        &result.report_path,
    ]
    .into_iter()
    .chain(result.mtl_path.iter())
    {
        assert!(listed.contains(p));
    }
    let meta: AssetMeta = serde_json::from_slice(&bytes(&result.meta_path)).unwrap();
    assert_eq!(meta.input_hash, build.input_hash);
    assert_eq!(meta.parts[0].supports, req.parts[0].supports);
    assert_eq!(meta.parts[0].geometry_hash, req.parts[0].geometry_hash);
    assert_eq!(meta.parts[0].corner_count, 6);
    assert!(result.meta_path.ends_with("asset.meta.json"));
    assert!(result.report_path.ends_with("asset.report.json"));
    let report = json_file(&result.report_path);
    assert_eq!(report["revision"], req.revision.0);
    assert_eq!(report["skipped_checks"]["contact"], "not requested");
    assert_eq!(report["extensions"]["losses"], json!(result.losses));
}

#[test]
fn glb_world_space_seams_materials_and_sidecars() -> Result<()> {
    let dir = Temp::new();
    let req = request(&dir);
    let result = compile_and_publish(&req)?;
    verify_outputs(&req, &result);
    assert_eq!(result.manifest.outputs.len(), 3);
    let data = bytes(&result.geometry_path);
    let glb = gltf::Glb::from_slice(&data).unwrap();
    assert_eq!(glb.header.length as usize, data.len());
    assert_eq!(glb.header.version, 2);
    assert_eq!(glb.json.len() % 4, 0);
    assert_eq!(glb.bin.unwrap().len() % 4, 0);
    let json: Value = serde_json::from_slice(&glb.json).unwrap();
    assert_eq!(
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]["KHR_texture_transform"]
            ["offset"],
        json!([0.5, 0.25])
    );
    let (doc, buffers, images) = gltf::import(&result.geometry_path).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].width, images[0].height), (3, 2));
    assert_eq!(&images[0].pixels[..4], &[1, 2, 3, 255]);
    assert!(matches!(
        doc.images().next().unwrap().source(),
        gltf::image::Source::View { .. }
    ));
    assert_eq!(doc.materials().count(), 2);
    let mat = doc.materials().next().unwrap();
    let pbr = mat.pbr_metallic_roughness();
    assert_eq!(pbr.base_color_factor(), [0.5, 0.25, 1., 0.75]);
    assert_eq!(pbr.metallic_factor(), 0.25);
    assert_eq!(pbr.roughness_factor(), 0.5);
    assert_eq!(mat.emissive_factor(), [0.25, 0., 0.]);
    assert_eq!(
        pbr.base_color_texture().unwrap().texture().source().index(),
        0
    );
    let scene = doc.default_scene().unwrap();
    assert_eq!(scene.name(), Some(req.scene_id.as_str()));
    assert_eq!(scene.nodes().count(), 2);
    for (node, part) in scene.nodes().zip(&req.parts) {
        let transform =
            DMat4::from_cols_array_2d(&node.transform().matrix().map(|c| c.map(f64::from)));
        let prim = node.mesh().unwrap().primitives().next().unwrap();
        assert_eq!(prim.material().name(), Some(part.material_name.as_str()));
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let positions: Vec<_> = reader.read_positions().unwrap().collect();
        assert_eq!(positions.len(), 5);
        assert_eq!(prim.bounding_box().min, [-1., -0.5, 0.]);
        assert_eq!(prim.bounding_box().max, [1., 0.5, 0.]);
        assert_eq!(reader.read_normals().unwrap().count(), 5);
        let uv: Vec<_> = reader.read_tex_coords(0).unwrap().into_f32().collect();
        for (i, index) in reader.read_indices().unwrap().into_u32().enumerate() {
            let p = DVec3::from_array(positions[index as usize].map(f64::from));
            let original = part.mesh.positions[part.mesh.indices[i / 3][i % 3] as usize];
            assert!(
                transform
                    .transform_point3(p)
                    .abs_diff_eq(part.transform.matrix()?.transform_point3(original), 1e-6)
            );
            assert_eq!(
                uv[index as usize],
                part.mesh.corner_uvs["uv0"][i].as_vec2().to_array()
            );
        }
    }
    let imported = import_gltf(&result.geometry_path, None)?;
    assert_eq!(
        (
            imported.mesh.positions.len(),
            imported.triangle_count,
            imported.connected_components
        ),
        (10, 4, 2)
    );
    assert!(
        imported
            .bounds
            .min
            .abs_diff_eq(DVec3::new(-4., 0., -1.), 1e-6)
    );
    assert!(
        imported
            .bounds
            .max
            .abs_diff_eq(DVec3::new(4., 6., 1.), 1e-6)
    );
    let fitted = import_gltf(
        &result.geometry_path,
        Some(&ImportOptions {
            orientation: Orientation {
                up: Axis::PosZ,
                forward: Axis::NegY,
            },
            fit: MeshFit {
                mode: FitMode::Contain,
                size: Some(DVec3::splat(2.)),
            },
            pivot: PivotSpec::Named(Pivot::BottomCenter),
            pivot_anchor_pos: None,
        }),
    )?;
    assert_eq!(fitted.bounds.min.y, 0.);
    assert!((fitted.bounds.size().max_element() - 2.).abs() < 1e-7);
    assert!(
        fitted
            .inverse_normalization
            .transform_point3(fitted.mesh.positions[1])
            .abs_diff_eq(imported.mesh.positions[1], 1e-8)
    );
    Ok(())
}

#[test]
fn glb_shares_mesh_across_twenty_placements() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.parts = (0..20)
        .map(|i| {
            let mut p = part(&format!("module_{i}"), "stone");
            p.mesh.corner_uvs.get_mut("uv0").unwrap()[3] = DVec2::ZERO;
            let t = f64::from(i);
            p.transform = Transform3 {
                translation: DVec3::new(t * 2., 1., -t),
                rotation: DQuat::from_rotation_y(t * 0.13),
                scale: DVec3::new(1.5, 2., 1.),
            };
            p
        })
        .collect();
    let shared = dir.0.join("shared.glb");
    let unshared = dir.0.join("unshared.glb");
    // The world-origin pivot bakes a different local offset into each copy.
    // Both files must still reproduce the very same world-space scene.
    for (path, pivot, expected) in [
        (&shared, Pivot::BoundsCenter, 1),
        (&unshared, Pivot::Origin, 20),
    ] {
        req.pivot = PivotSpec::Named(pivot);
        let stats = export_glb(&req.parts, &req, path)?;
        assert_eq!((stats.unique_meshes, stats.node_count), (expected, 20));
        assert_eq!((stats.vertex_count, stats.triangle_count), (80, 40));
        let (doc, buffers, _) = gltf::import(path).unwrap();
        assert_eq!(doc.meshes().count(), expected);
        assert_eq!(doc.nodes().count(), 20);
        assert_eq!(doc.default_scene().unwrap().nodes().count(), 20);
        assert_eq!(doc.accessors().count(), expected * 4);
        for (node, p) in doc.nodes().zip(&req.parts) {
            assert_eq!(node.name().unwrap(), format!("{}_LOD0", p.name));
            let mesh = node.mesh().unwrap();
            assert_eq!(mesh.index(), if expected == 1 { 0 } else { node.index() });
            let prim = mesh.primitives().next().unwrap();
            let world =
                DMat4::from_cols_array_2d(&node.transform().matrix().map(|c| c.map(f64::from)));
            let positions: Vec<_> = prim
                .reader(|b| Some(&buffers[b.index()]))
                .read_positions()
                .unwrap()
                .map(|v| world.transform_point3(DVec3::from_array(v.map(f64::from))))
                .collect();
            assert_eq!(positions.len(), p.mesh.positions.len());
            let original = p.transform.matrix()?;
            let reference: Vec<_> = p
                .mesh
                .positions
                .iter()
                .map(|&v| original.transform_point3(v))
                .collect();
            let actual = Aabb3::from_points(&positions).unwrap();
            let bounds = Aabb3::from_points(&reference).unwrap();
            assert!(actual.min.abs_diff_eq(bounds.min, 1e-5));
            assert!(actual.max.abs_diff_eq(bounds.max, 1e-5));
        }
        let flat = import_gltf(path, None)?;
        assert_eq!((flat.mesh.positions.len(), flat.triangle_count), (80, 40));
    }
    let (small, large) = (bytes(shared).len(), bytes(unshared).len());
    println!("20 modules, shared {small} bytes, unshared {large} bytes");
    assert!(small * 3 < large);
    Ok(())
}

#[test]
fn glb_selects_each_slots_color_and_texture_channel() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.parts.truncate(1);
    let p = &mut req.parts[0];
    p.supports.clear();
    let slots = [MaterialSlotId::new("brick")?, MaterialSlotId::new("trim")?];
    p.mesh.face_materials = slots.to_vec();
    p.mesh.corner_uvs.insert("uv1".into(), vec![DVec2::ONE; 6]);
    p.authored_uv_channels.push("uv1".into());
    let colors = [[0.75, 0.25, 0., 1.], [0.25, 0.5, 0.75, 1.]];
    for (i, slot) in slots.iter().enumerate() {
        let mut def = p.material.clone();
        def.base_color = Some(colors[i]);
        def.textures
            .get_mut(&TextureSlot::Albedo)
            .unwrap()
            .uv_channel = Some(format!("uv{i}"));
        p.materials.insert(slot.clone(), def);
    }
    let out = compile_and_publish(&req)?;
    let (doc, _, images) = gltf::import(&out.geometry_path).unwrap();
    assert_eq!(images.len(), 1);
    let mesh = doc.meshes().next().unwrap();
    assert_eq!(mesh.primitives().count(), 2);
    for (i, prim) in mesh.primitives().enumerate() {
        assert_eq!(prim.indices().unwrap().count(), 3);
        assert_eq!(prim.material().name(), Some(slots[i].as_str()));
        let pbr = prim.material().pbr_metallic_roughness();
        assert_eq!(pbr.base_color_factor().map(f64::from), colors[i]);
        assert_eq!(pbr.base_color_texture().unwrap().tex_coord(), i as u32);
    }
    let imported = import_gltf(&out.geometry_path, None)?;
    assert_eq!(imported.mesh.face_materials, slots);
    for (i, slot) in slots.iter().enumerate() {
        assert_eq!(imported.materials[slot].base_color, Some(colors[i]));
    }
    req.parts[0].materials.remove(&slots[1]);
    let path = dir.0.join("fallback.glb");
    export_glb(&req.parts, &req, &path)?;
    let mixed = import_gltf(&path, None)?;
    assert_eq!(mixed.materials[&slots[0]].base_color, Some(colors[0]));
    assert_eq!(
        mixed.materials[&slots[1]].base_color,
        req.parts[0].material.base_color
    );
    Ok(())
}

#[test]
fn glb_does_not_alias_different_attributes_or_materials() -> Result<()> {
    let dir = Temp::new();
    let req = request(&dir);
    let mut parts: Vec<_> = (0..5).map(|i| part(&format!("p{i}"), "same")).collect();
    parts[1].mesh.corner_normals.fill(DVec3::X);
    parts[2].mesh.corner_uvs.get_mut("uv0").unwrap()[0] = DVec2::Y;
    parts[3].mesh.corner_colors = vec![[0.5; 4]; 6];
    parts[4]
        .materials
        .insert(MaterialSlotId::new("same")?, MaterialDef::default());
    let path = dir.0.join("variants.glb");
    let stats = export_glb(&parts, &req, &path)?;
    assert_eq!(stats.unique_meshes, 5);
    let (doc, _, _) = gltf::import(path).unwrap();
    assert_eq!(doc.materials().count(), 2);
    assert_eq!(doc.meshes().count(), 5);
    Ok(())
}

#[test]
fn glb_rejects_exporter_before_writing() {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.axis_conversion = AxisConversion::Exporter;
    let path = dir.0.join("bad.glb");
    assert!(matches!(
        export_glb(&[], &req, &path),
        Err(PolykeelError::Diagnostic { .. })
    ));
    assert!(matches!(
        compile_and_publish(&req),
        Err(PolykeelError::Diagnostic { .. })
    ));
    assert!(!path.exists() && !req.output_dir.exists());
}

#[test]
fn obj_mtl_relative_image_and_mixed_uvs() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.format = ExportFormat::Obj;
    req.parts[0].mesh.corner_colors = vec![[1.; 4]; 6];
    req.parts[0]
        .mesh
        .corner_uvs
        .insert("atlas".into(), vec![DVec2::Y; 6]);
    req.parts[0].authored_uv_channels.push("atlas".into());
    req.parts[1].authored_uv_channels.clear();
    req.parts[1].material.preview_projection = Some(PreviewProjection::WorldBox);
    let result = compile_and_publish(&req)?;
    verify_outputs(&req, &result);
    assert_eq!(result.manifest.outputs.len(), 5);
    for topic in ["hierarchy", "vertex colors", "atlas"] {
        assert!(result.losses.iter().any(|s| s.contains(topic)));
    }
    let obj = fs::read_to_string(&result.geometry_path).unwrap();
    assert!(obj.starts_with("mtllib asset.mtl\no A_LOD0"));
    assert!(obj.contains("usemtl paint\nf 1/1/1 2/2/2 3/3/3"));
    assert!(obj.contains("f 5//7 6//8 7//9"));
    let mtl = fs::read_to_string(result.mtl_path.as_ref().unwrap()).unwrap();
    assert!(mtl.contains("newmtl paint\nKd 0.5 0.25 1\nd 0.75"));
    let uri = mtl
        .lines()
        .find_map(|line| line.strip_prefix("map_Kd "))
        .unwrap();
    assert!(Path::new(uri).is_relative());
    assert_eq!(
        bytes(result.geometry_path.with_file_name(uri)),
        bytes(dir.0.join("공유 텍스처.png"))
    );
    let loaded = import_obj(&result.geometry_path)?;
    assert_eq!(loaded.material_slots.len(), 2);
    let paint = &loaded.materials[&MaterialSlotId::new("paint")?];
    assert_eq!(paint.base_color, req.parts[0].material.base_color);
    let map = paint.textures[&TextureSlot::Albedo].uri.as_ref().unwrap();
    assert_eq!(bytes(map), bytes(dir.0.join("공유 텍스처.png")));
    assert_eq!(loaded.triangle_count, 4);
    assert_eq!(loaded.mesh.positions.len(), 8);
    assert_eq!(loaded.mesh.corner_normals.len(), 12);
    assert_eq!(loaded.partial_uvs["uv0"][0], Some(DVec2::new(0.5, 0.25)));
    assert_eq!(loaded.partial_uvs["uv0"][6], None);
    let poly = dir.0.join("concave.obj");
    fs::write(
        &poly,
        "v 0 0 0\nv 2 0 0\nv 1 1 0\nv 2 2 0\nv 0 2 0\nf -5 -4 -3 -2 -1",
    )
    .unwrap();
    let loaded = import_obj(&poly)?;
    assert_eq!(loaded.triangle_count, 3);
    assert_eq!(loaded.mesh.surface_area()?, 3.);
    fs::write(&poly, "v 0 0 0\nf 1 1 0").unwrap();
    assert!(import_obj(&poly).is_err());
    Ok(())
}

#[test]
fn uv_handoff_validates_remap_hashes_and_companion_files() -> Result<()> {
    let dir = Temp::new();
    let part = part("A", "paint");
    let export = export_uv_handoff(&part, &part.mesh, &dir.0)?;
    assert_eq!(export.corner_count, 6);
    assert_eq!(
        json_file(dir.0.join("uv_handoff_export.json")),
        json!(export)
    );
    assert_eq!(
        import_obj(&dir.0.join(&export.mesh_path))?.mesh.indices,
        part.mesh.indices
    );
    let map = json_file(dir.0.join(&export.corner_map_path));
    assert_eq!(map["corners"][3]["vertex"], 0);
    assert_eq!(map["corners"][3]["source_face"], 1);
    let path = dir.0.join("attachment.json");
    let mut doc = json!({"schema_version":1,"kind":"uv_attachment","part_id":export.part_id,"variant":export.variant,
        "source_geometry_hash":export.geometry_hash,"source_topology_hash":export.topology_hash,"channel":"atlas",
        "encoding":"float32x2","indexing":"corner","corner_map":export.corner_map_path,"data":part.mesh.corner_uvs["uv0"]});
    let load = |doc: &Value| {
        fs::write(&path, doc.to_string()).unwrap();
        load_uv_attachment(
            &path,
            &part.part_id,
            part.geometry_hash,
            part.topology_hash,
            export.corner_count,
        )
    };
    let loaded = load(&doc)?;
    assert_eq!(loaded.uvs, part.mesh.corner_uvs["uv0"]);
    assert_ne!(loaded.uvs[0], loaded.uvs[3]);
    let stream: Vec<_> = loaded
        .uvs
        .iter()
        .rev()
        .flat_map(|uv| uv.as_vec2().to_array())
        .flat_map(f32::to_le_bytes)
        .collect();
    fs::write(dir.0.join("coords.bin"), stream).unwrap();
    doc["data"] = json!("coords.bin");
    doc["corner_map"] = json!([5, 4, 3, 2, 1, 0]);
    let mapped = load(&doc)?;
    assert_eq!(mapped.uvs[0], DVec2::ZERO);
    assert_ne!(mapped.corner_mapping_hash, loaded.corner_mapping_hash);
    doc["corner_mapping_hash"] = json!(mapped.corner_mapping_hash);
    assert_eq!(load(&doc)?.uvs, loaded.uvs);
    for (key, bad) in [
        (
            "source_geometry_hash",
            json!(ContentHash::from_bytes(b"stale")),
        ),
        ("source_topology_hash", json!(part.geometry_hash)),
        ("corner_mapping_hash", json!(loaded.corner_mapping_hash)),
        ("part_id", json!("B")),
        ("variant", json!("high")),
        ("data", json!("../coords.bin")),
        ("corner_map", json!([0, 1, 2, 2, 4, 5])),
        ("corner_map", json!([0, 1, 2, 3, 4, 6])),
        ("data", json!([[0, 0]])),
        ("indexing", json!("vertex")),
    ] {
        let mut broken = doc.clone();
        broken[key] = bad;
        assert!(
            matches!(
                load(&broken),
                Err(PolykeelError::Diagnostic {
                    code: DiagnosticCode::UvMappingAmbiguous,
                    ..
                })
            ),
            "{key}"
        );
    }
    fs::write(dir.0.join("coords.bin"), [0xff; 48]).unwrap();
    assert!(matches!(
        load(&doc),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::UvMappingAmbiguous,
            ..
        })
    ));
    Ok(())
}

#[test]
fn bake_cage_preserves_order_and_previous_manifest() -> Result<()> {
    let dir = Temp::new();
    let mut low = part("panel", "paint");
    low.variant = Variant::Low;
    let mut high = low.clone();
    high.variant = Variant::High;
    high.mesh.positions[0].z = 0.1;
    high.geometry_hash = high.mesh.geometry_hash()?;
    let mut cage = low.mesh.clone();
    for p in &mut cage.positions {
        p.z += 0.2;
    }
    let publish = |mesh: Option<&TriMesh>| {
        export_bake_handoff(
            &[BakePairInput {
                pair_id: "panel_bake",
                high: &high,
                low: &low,
                cage: mesh,
            }],
            &dir.0,
        )
    };
    assert!(publish(None)?.pairs[0].cage.is_none());
    let manifest = publish(Some(&cage))?;
    let file = dir.0.join("bake_handoff.json");
    let previous = bytes(&file);
    assert_eq!(json_file(&file), json!(manifest));
    let pair = &manifest.pairs[0];
    assert_eq!(pair.high_poly.geometry_hash, high.geometry_hash);
    assert_eq!(pair.low_poly.geometry_hash, low.geometry_hash);
    let output = pair.cage.as_ref().unwrap();
    assert_eq!(output.topology_hash, low.topology_hash);
    assert_eq!(
        import_obj(&dir.0.join(&output.path))?.mesh.positions,
        cage.positions
    );
    let mut reversed = cage.clone();
    reversed.indices[0].swap(1, 2);
    let mut extra = cage.clone();
    extra.positions.push(DVec3::ONE);
    for invalid in [&reversed, &extra] {
        assert!(matches!(
            publish(Some(invalid)),
            Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::CageTopologyMismatch,
                ..
            })
        ));
    }
    assert_eq!(bytes(file), previous);
    Ok(())
}

#[test]
fn texture_pinning_and_failed_publication_preserve_completed_bundle() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    let image = dir.0.join("공유 텍스처.png");
    let hash = ContentHash::from_bytes(&bytes(&image)).to_string();
    let verified = load_and_verify_texture(&image, Some(&hash))?;
    assert_eq!(verified.hash, hash);
    assert_eq!(
        (verified.width, verified.height, verified.format),
        (3, 2, image::ImageFormat::Png)
    );
    req.embed_textures = false;
    req.parts[0]
        .material
        .textures
        .get_mut(&TextureSlot::Albedo)
        .unwrap()
        .extensions
        .insert("hash".into(), json!(hash));
    req.parts[1].authored_uv_channels.clear();
    let first = compile_and_publish(&req)?;
    verify_outputs(&req, &first);
    assert_eq!(first.manifest.outputs.len(), 4);
    let (doc, _, images) = gltf::import(&first.geometry_path).unwrap();
    assert_eq!(images.len(), 1);
    assert!(
        matches!(doc.images().next().unwrap().source(),gltf::image::Source::Uri{uri,..} if Path::new(uri).is_relative())
    );
    assert!(
        doc.meshes()
            .nth(1)
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .get(&gltf::Semantic::TexCoords(0))
            .is_none()
    );
    let previous = bytes(&first.build_path);
    let old_glb = bytes(&first.geometry_path);
    image::RgbaImage::new(1, 1).save(&image).unwrap();
    assert!(load_and_verify_texture(&image, Some(&hash)).is_err());
    assert!(compile_and_publish(&req).is_err());
    assert_eq!(bytes(&first.build_path), previous);
    assert_eq!(fs::read_dir(&req.output_dir).unwrap().count(), 2);
    req.parts[0].material.textures.clear();
    let second = compile_and_publish(&req)?;
    assert_ne!(first.job_id, second.job_id);
    assert_eq!(bytes(first.geometry_path), old_glb);
    verify_outputs(&req, &second);
    fs::write(&image, b"bad").unwrap();
    assert!(load_and_verify_texture(&image, None).is_err());
    Ok(())
}

#[test]
fn shared_accessors_keep_slots_external_uvs_and_hard_normals() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.parts.truncate(1);
    let p = &mut req.parts[0];
    p.supports.clear();
    p.mesh.face_materials = vec![MaterialSlotId::new("A")?, MaterialSlotId::new("B")?];
    p.mesh.corner_normals[4] = DVec3::Y;
    p.mesh
        .corner_uvs
        .insert("atlas".into(), vec![DVec2::new(0.25, 0.75); 6]);
    p.uv_binding_status = UvBindingStatus::Attached;
    p.material
        .textures
        .get_mut(&TextureSlot::Albedo)
        .unwrap()
        .uv_channel = Some("atlas".into());
    req.pivot = PivotSpec::Named(Pivot::Origin);
    let out = compile_and_publish(&req)?;
    let (doc, _, _) = gltf::import(&out.geometry_path).unwrap();
    let node = doc.nodes().find(|n| n.mesh().is_some()).unwrap();
    assert!(
        node.transform()
            .decomposed()
            .0
            .iter()
            .all(|v| v.abs() < 1e-5)
    );
    assert_eq!(node.mesh().unwrap().primitives().count(), 2);
    assert_eq!(doc.materials().count(), 2);
    for mat in doc.materials() {
        assert_eq!(
            mat.pbr_metallic_roughness()
                .base_color_texture()
                .unwrap()
                .tex_coord(),
            1
        );
    }
    let data = bytes(&out.geometry_path);
    let glb = gltf::Glb::from_slice(&data).unwrap();
    let mut json: Value = serde_json::from_slice(&glb.json).unwrap();
    json["buffers"][0]["uri"] = json!("mesh.bin");
    fs::write(dir.0.join("mesh.bin"), glb.bin.unwrap()).unwrap();
    let path = dir.0.join("model.gltf");
    fs::write(&path, json.to_string()).unwrap();
    let loaded = import_gltf(&path, None)?;
    assert_eq!(loaded.mesh.positions.len(), 6);
    assert_eq!(loaded.mesh.face_materials, req.parts[0].mesh.face_materials);
    assert_eq!(loaded.mesh.corner_uvs, req.parts[0].mesh.corner_uvs);
    assert!(loaded.mesh.corner_normals[4].abs_diff_eq(-DVec3::X, 1e-6));
    Ok(())
}

#[test]
fn obj_axis_reflection_converts_once_and_keeps_winding() -> Result<()> {
    let dir = Temp::new();
    let mut req = request(&dir);
    req.format = ExportFormat::Obj;
    req.preset = ExportPreset::Unreal;
    req.parts = vec![part("panel", "paint")];
    req.parts[0].transform.translation = DVec3::new(1., 2., 3.);
    for conversion in [AxisConversion::Importer, AxisConversion::Exporter] {
        req.axis_conversion = conversion;
        let result = compile_and_publish(&req)?;
        let mesh = import_obj(&result.geometry_path)?.mesh;
        let [a, b, c] = mesh.indices[0].map(|v| mesh.positions[v as usize]);
        assert!(
            (b - a)
                .cross(c - a)
                .normalize()
                .abs_diff_eq(mesh.corner_normals[0], 1e-9)
        );
        if conversion == AxisConversion::Exporter {
            assert_eq!(a, DVec3::new(300., -100., 200.));
            assert_eq!(mesh.indices[0], [0, 2, 1]);
            assert_eq!(mesh.corner_uvs["uv0"][1], DVec2::ONE);
            assert_eq!(json_file(result.meta_path)["coordinates"]["unit"], "cm");
        } else {
            assert_eq!(a, DVec3::new(1., 2., 3.));
            assert_eq!(mesh.indices[0], [0, 1, 2]);
        }
    }
    Ok(())
}

#[test]
fn failure_at_final_rename_cleans_only_this_job() -> Result<()> {
    let dir = Temp::new();
    let req = request(&dir);
    let occupied = req.output_dir.join("asset.build.json");
    fs::create_dir_all(&occupied).unwrap();
    fs::write(occupied.join("keep"), "keep").unwrap();
    assert!(compile_and_publish(&req).is_err());
    assert_eq!(fs::read_dir(&req.output_dir).unwrap().count(), 1);
    assert_eq!(bytes(occupied.join("keep")), b"keep");
    Ok(())
}
