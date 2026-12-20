use crate::{
    ABSENT, ExportMeshPart, ExportRequest, ImportOptions, ImportedMesh, PlacementInfo, Result,
    SourceLayout, Surface, invalid,
    texture_io::{TextureTransform, albedo},
    types::normal,
};
use gltf::{Glb, Semantic, mesh::Mode};
use polykeel_core::*;
use polykeel_ir::{AxisConversion, FilterMode, MaterialDef, WrapMode};
use polykeel_mesh::TriMesh;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

#[derive(Debug, Default)]
pub struct GltfExportStats {
    /// Counts after placing each instance, as seen by the flattened importer.
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub unique_meshes: usize,
    pub node_count: usize,
    pub losses: Vec<String>,
}

#[derive(Default)]
struct GlbWriter {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    samplers: Vec<Value>,
    materials: Vec<Value>,
    extensions: BTreeSet<&'static str>,
}

impl GlbWriter {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut view = json!({"buffer":0, "byteOffset":self.bin.len(), "byteLength":bytes.len()});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, data: &[u8], count: usize, kind: &str) -> usize {
        let index = kind == "SCALAR";
        let view = self.view(data, Some(if index { 34963 } else { 34962 }));
        self.accessors.push(json!({"bufferView":view, "componentType":if index {5125} else {5126}, "count":count, "type":kind}));
        self.accessors.len() - 1
    }

    fn material(
        &mut self,
        part: &ExportMeshPart,
        def: &MaterialDef,
        channels: &[&str],
        embed: bool,
        path: &Path,
        losses: &mut Vec<String>,
    ) -> Result<Value> {
        let color = def.base_color.unwrap_or([1.; 4]);
        let emission = def.emissive.unwrap_or_default();
        let strength = emission.max_element().max(1.);
        let mut material = json!({
            "pbrMetallicRoughness": {"baseColorFactor": color,
                "metallicFactor": def.metallic.unwrap_or(0.), "roughnessFactor":def.roughness.unwrap_or(1.)},
            "emissiveFactor": emission / strength,
        });
        if color[3] < 1. {
            material["alphaMode"] = json!("BLEND");
        }
        if strength > 1. {
            self.extensions.insert("KHR_materials_emissive_strength");
            material["extensions"]["KHR_materials_emissive_strength"] =
                json!({"emissiveStrength":strength});
        }
        let Some((binding, image)) = albedo(def, losses)? else {
            return Ok(material);
        };
        if channels.is_empty() {
            losses.push(format!(
                "{}: albedo omitted without exportable UVs",
                part.part_id
            ));
            return Ok(material);
        }
        let source = if let Some(id) = self.images.iter().position(|v| v["name"] == image.hash) {
            id
        } else {
            let mut info = json!({"name":image.hash,"mimeType":image.format.to_mime_type()});
            if embed {
                info["bufferView"] = json!(self.view(&image.bytes, None));
            } else {
                info["uri"] = json!(image.copy_relative(path)?);
            }
            self.images.push(info);
            self.images.len() - 1
        };
        let mut texture = json!({"source":source});
        if let Some(sampler) = &binding.sampler {
            let wrap = |mode| match mode {
                Some(WrapMode::Clamp) => 33071,
                Some(WrapMode::Mirror) => 33648,
                _ => 10497,
            };
            let mut desc = json!({"wrapS":wrap(sampler.wrap_u), "wrapT":wrap(sampler.wrap_v)});
            for (key, mode) in [
                ("minFilter", sampler.min_filter),
                ("magFilter", sampler.mag_filter),
            ] {
                if let Some(mode) = mode {
                    desc[key] = json!(if mode == FilterMode::Nearest {
                        9728
                    } else {
                        9729
                    });
                }
            }
            texture["sampler"] = json!(intern(&mut self.samplers, desc));
        }
        let mut info = json!({"index":intern(&mut self.textures,texture),"texCoord":part.albedo_channel_for(def, channels)?});
        if TextureTransform::read(binding, channels.len())?.is_some() {
            self.extensions.insert("KHR_texture_transform");
            info["extensions"]["KHR_texture_transform"] =
                binding.extensions["KHR_texture_transform"].clone();
        }
        material["pbrMetallicRoughness"]["baseColorTexture"] = info;
        Ok(material)
    }

    fn finish(self, mut root: Value, path: &Path) -> Result<()> {
        root["buffers"] = json!([{"byteLength": self.bin.len()}]);
        root["bufferViews"] = Value::Array(self.views);
        root["accessors"] = Value::Array(self.accessors);
        root["materials"] = Value::Array(self.materials);
        for (key, values) in [
            ("textures", self.textures),
            ("images", self.images),
            ("samplers", self.samplers),
        ] {
            if !values.is_empty() {
                root[key] = Value::Array(values);
            }
        }
        if !self.extensions.is_empty() {
            root["extensionsUsed"] = json!(self.extensions);
        }
        let json = serde_json::to_vec(&root).map_err(invalid)?;
        let length =
            u32::try_from(28 + json.len().next_multiple_of(4) + self.bin.len().next_multiple_of(4))
                .map_err(|_| invalid("GLB exceeds 4 GiB"))?;
        let glb = Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length,
            },
            json: json.into(),
            bin: Some(self.bin.into()),
        };
        glb.to_writer(std::fs::File::create(path).map_err(invalid)?)
            .map_err(invalid)
    }
}

fn intern(list: &mut Vec<Value>, value: Value) -> usize {
    if let Some(id) = list.iter().position(|v| *v == value) {
        return id;
    }
    list.push(value);
    list.len() - 1
}

fn floats<const N: usize>(value: [f64; N]) -> Result<[f32; N]> {
    let data = value.map(|v| v as f32);
    if data.iter().any(|v| !v.is_finite()) {
        return Err(PolykeelError::NonFinite);
    }
    Ok(data)
}

#[derive(Default)]
struct PrimitiveData {
    indices: Vec<u8>,
    material: usize,
}

struct RenderMesh<'a> {
    attributes: Vec<(String, &'static str, Vec<u8>)>,
    groups: BTreeMap<&'a str, PrimitiveData>,
    vertex_count: usize,
    min: [f32; 3],
    max: [f32; 3],
}

fn render_vertices<'a>(
    part: &'a ExportMeshPart,
    channels: &[&str],
    pivot: DVec3,
) -> Result<RenderMesh<'a>> {
    let mesh = &part.mesh;
    let mut attributes = vec![
        ("POSITION".to_owned(), "VEC3", Vec::new()),
        ("NORMAL".to_owned(), "VEC3", Vec::new()),
    ];
    for i in 0..channels.len() {
        attributes.push((format!("TEXCOORD_{i}"), "VEC2", Vec::new()));
    }
    if !mesh.corner_colors.is_empty() {
        attributes.push(("COLOR_0".to_owned(), "VEC4", Vec::new()));
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut lookup = HashMap::new();
    let mut groups = BTreeMap::<&str, PrimitiveData>::new();
    let mut key = Vec::new();
    for (face, tri) in mesh.indices.iter().enumerate() {
        let group = groups.entry(part.slot(mesh, face)).or_default();
        for (j, &position) in tri.iter().enumerate() {
            let corner = 3 * face + j;
            key.clear();
            key.push(position);
            key.extend(floats(normal(mesh, corner)?.to_array())?.map(f32::to_bits));
            for channel in channels {
                key.extend(floats(mesh.corner_uvs[*channel][corner].to_array())?.map(f32::to_bits));
            }
            if let Some(color) = mesh.corner_colors.get(corner) {
                if color.iter().any(|v| !(0.0..=1.).contains(v)) {
                    return Err(invalid("invalid vertex color"));
                }
                key.extend(color.map(f32::to_bits));
            }
            let index = if let Some(&id) = lookup.get(&key) {
                id
            } else {
                let id = lookup.len() as u32;
                lookup.insert(key.clone(), id);
                let p = floats((mesh.positions[position as usize] - pivot).to_array())?;
                for i in 0..3 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                    attributes[0].2.extend_from_slice(&p[i].to_le_bytes());
                }
                let mut values = key[1..].iter();
                for (_, kind, data) in &mut attributes[1..] {
                    let size = match *kind {
                        "VEC2" => 2,
                        "VEC3" => 3,
                        _ => 4,
                    };
                    for v in values.by_ref().take(size) {
                        data.extend_from_slice(&v.to_le_bytes());
                    }
                }
                id
            };
            group.indices.extend_from_slice(&index.to_le_bytes());
        }
    }
    Ok(RenderMesh {
        attributes,
        groups,
        vertex_count: lookup.len(),
        min,
        max,
    })
}

impl RenderMesh<'_> {
    // Hash final little-endian streams separately to avoid another mesh-sized buffer.
    // Include the channel and slot names carried in primitive extras on reimport.
    fn mesh_content_key(&self, channels: &[&str]) -> Result<ContentHash> {
        let mut key = serde_json::to_vec(&(channels, self.attributes.len(), self.groups.len()))
            .map_err(invalid)?;
        for (name, _, data) in &self.attributes {
            key.extend_from_slice(name.as_bytes());
            key.push(0);
            key.extend_from_slice(&ContentHash::from_bytes(data).0);
        }
        for (slot, group) in &self.groups {
            key.extend_from_slice(slot.as_bytes());
            key.push(0);
            key.extend_from_slice(&(group.material as u64).to_le_bytes());
            key.extend_from_slice(&ContentHash::from_bytes(&group.indices).0);
        }
        Ok(ContentHash::from_bytes(&key))
    }

    fn write_primitives(self, writer: &mut GlbWriter, channels: &[&str]) -> Vec<Value> {
        let mut attrs = json!({});
        for (name, kind, data) in self.attributes {
            let index = writer.accessor(&data, self.vertex_count, kind);
            if name == "POSITION" {
                writer.accessors[index]["min"] = json!(self.min);
                writer.accessors[index]["max"] = json!(self.max);
            }
            attrs[name] = json!(index);
        }
        let mut primitives = Vec::with_capacity(self.groups.len());
        for (slot, group) in self.groups {
            let indices = writer.accessor(&group.indices, group.indices.len() / 4, "SCALAR");
            primitives.push(
                json!({"attributes":attrs, "indices":indices, "material":group.material,
                "extras":{"material_slot":slot, "uv_channels":channels}}),
            );
        }
        primitives
    }
}

pub fn export_glb(
    parts: &[ExportMeshPart],
    req: &ExportRequest,
    out_path: &Path,
) -> Result<GltfExportStats> {
    if req.axis_conversion == AxisConversion::Exporter {
        return Err(invalid("glTF forbids exporter axis conversion"));
    }
    if parts.is_empty() {
        return Err(invalid("no mesh parts"));
    }
    let mut writer = GlbWriter::default();
    let mut stats = GltfExportStats::default();
    let mut nodes = Vec::with_capacity(parts.len());
    let mut meshes = Vec::new();
    let mut shared = HashMap::<ContentHash, gltf_json::Index<gltf_json::Mesh>>::new();
    for part in parts {
        part.validate(&part.mesh)?;
        let pivot = part.pivot(req)?;
        let transform = part.transform;
        let translation = transform.matrix()?.transform_point3(pivot);
        let scale = floats(transform.scale.to_array())?;
        if scale.contains(&0.) {
            return Err(invalid("scale underflow"));
        }
        let name = part.output_name();
        let channels = part.channels(&part.mesh);
        let mut mesh = render_vertices(part, &channels, pivot)?;
        for (&slot, group) in &mut mesh.groups {
            let slot = MaterialSlotId::new(slot)?;
            let def = part.materials.get(&slot).unwrap_or(&part.material);
            let mut material = writer.material(
                part,
                def,
                &channels,
                req.embed_textures,
                out_path,
                &mut stats.losses,
            )?;
            material["name"] = json!(slot);
            group.material = intern(&mut writer.materials, material);
        }
        stats.vertex_count += mesh.vertex_count;
        stats.triangle_count += part.mesh.indices.len();
        let key = mesh.mesh_content_key(&channels)?;
        let index = shared.entry(key).or_insert_with(|| {
            let index = gltf_json::Index::new(meshes.len() as u32);
            let primitives = mesh.write_primitives(&mut writer, &channels);
            meshes.push(json!({"name":name,"primitives":primitives}));
            index
        });
        nodes.push(
            json!({"name":name, "mesh":index, "translation":floats(translation.to_array())?,
            "rotation":floats(transform.rotation.to_array())?, "scale":scale,
            "extras":{"part_id":part.part_id, "node_id":part.node_id}}),
        );
    }
    stats.unique_meshes = meshes.len();
    stats.node_count = nodes.len();
    writer.finish(
        json!({"asset":{"version":"2.0","generator":"Polykeel"},"scene":0,
        "scenes":[{"name":req.scene_id, "nodes":(0..nodes.len()).collect::<Vec<_>>()}],
        "nodes":nodes,"meshes":meshes}),
        out_path,
    )?;
    Ok(stats)
}

fn triangles(mode: Mode, indices: &[u32]) -> Result<Vec<[u32; 3]>> {
    match mode {
        Mode::Triangles if indices.len().is_multiple_of(3) => Ok(indices
            .chunks_exact(3)
            .map(|t| [t[0], t[1], t[2]])
            .collect()),
        Mode::TriangleStrip => Ok(indices
            .windows(3)
            .enumerate()
            .map(|(i, t)| [t[i % 2], t[1 - i % 2], t[2]])
            .collect()),
        Mode::TriangleFan => Ok(indices
            .windows(3)
            .map(|t| [indices[0], t[1], t[2]])
            .collect()),
        _ => Err(invalid("expected triangle primitives")),
    }
}

/// Flatten the default scene, including instance placement, before optional normalization.
pub fn import_gltf(
    path: &Path,
    orientation_scale_pivot: Option<&ImportOptions>,
) -> Result<ImportedMesh> {
    // gltf 1.4 assumes some malformed buffer views and accessors are unreachable.
    let imported = std::panic::catch_unwind(|| read_scene(path, None))
        .map_err(|_| invalid("invalid glTF data"))??;
    match orientation_scale_pivot {
        Some(options) => imported.normalized(options),
        None => Ok(imported),
    }
}

struct Placement<'a> {
    source: gltf::Mesh<'a>,
    world: DMat4,
    node: Option<gltf::Node<'a>>,
}

fn instances(document: &gltf::Document) -> Result<Vec<Placement<'_>>> {
    let Some(scene) = document
        .default_scene()
        .or_else(|| document.scenes().next())
    else {
        return Ok(document
            .meshes()
            .map(|source| Placement {
                source,
                world: DMat4::IDENTITY,
                node: None,
            })
            .collect());
    };
    let mut pending: Vec<_> = scene.nodes().map(|n| (n, DMat4::IDENTITY)).collect();
    pending.reverse();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    while let Some((node, parent)) = pending.pop() {
        if !seen.insert(node.index()) {
            return Err(invalid("repeated glTF node"));
        }
        let world = parent
            * DMat4::from_cols_array_2d(&node.transform().matrix().map(|col| col.map(f64::from)));
        if !world.is_finite() || world.determinant() == 0. {
            return Err(invalid("invalid glTF node transform"));
        }
        let start = pending.len();
        pending.extend(node.children().map(|child| (child, world)));
        pending[start..].reverse();
        if let Some(mesh) = node.mesh() {
            result.push(Placement {
                source: mesh,
                world,
                node: Some(node),
            });
        }
    }
    Ok(result)
}

pub(crate) fn read_scene(
    path: &Path,
    mut review: Option<&mut SourceLayout>,
) -> Result<ImportedMesh> {
    // Geometry QA doesn't decode images or follow file URIs in external GLBs.
    let (document, buffers) = if let Some(layout) = review.as_deref_mut() {
        layout.format = "glb";
        layout.join_seams = true;
        let file = gltf::Gltf::open(path).map_err(invalid)?;
        if file
            .document
            .buffers()
            .any(|b| !matches!(b.source(), gltf::buffer::Source::Bin))
        {
            return Err(invalid("review requires an embedded GLB buffer"));
        }
        let buffers = gltf::import_buffers(&file.document, None, file.blob).map_err(invalid)?;
        (file.document, buffers)
    } else {
        let (doc, buf, _) = gltf::import(path).map_err(invalid)?;
        (doc, buf)
    };
    let mut part_ids = BTreeSet::new();
    let mut attributes = BTreeSet::new();
    let mut mesh = TriMesh::default();
    let mut materials = BTreeMap::new();
    let mut uv_streams = BTreeMap::<String, Vec<Option<DVec2>>>::new();
    for Placement {
        source,
        world,
        node,
    } in instances(&document)?
    {
        let node_index = node.as_ref().map(|n| n.index());
        let name = node
            .as_ref()
            .and_then(|n| n.name())
            .or_else(|| source.name());
        let extras: Value = node
            .as_ref()
            .and_then(|n| n.extras().as_ref())
            .and_then(|v| serde_json::from_str(v.get()).ok())
            .unwrap_or_default();
        let mut part = extras["part_id"]
            .as_str()
            .or(name)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || {
                    node_index.map_or_else(
                        || format!("mesh_{}", source.index()),
                        |i| format!("node_{i}"),
                    )
                },
                String::from,
            );
        if review.is_some() && !part_ids.insert(part.clone()) {
            part = format!("{part}#{}", node_index.unwrap_or(source.index()));
            while !part_ids.insert(part.clone()) {
                part.push('#');
            }
        }
        let reflected = world.determinant() < 0.;
        let normal_matrix = world.inverse().transpose();
        let mut bases = HashMap::new();
        for prim in source.primitives() {
            let reader = prim.reader(|buffer| buffers.get(buffer.index()).map(|b| b.0.as_slice()));
            let accessor = prim
                .get(&Semantic::Positions)
                .ok_or_else(|| invalid("missing POSITION"))?;
            let count = accessor.count();
            let base = if let Some(&base) = bases.get(&accessor.index()) {
                base
            } else {
                let base = mesh.positions.len();
                if count > u32::MAX as usize - base {
                    return Err(invalid("too many vertices"));
                }
                let positions = reader
                    .read_positions()
                    .ok_or_else(|| invalid("invalid POSITION"))?;
                mesh.positions.extend(
                    positions.map(|p| world.transform_point3(DVec3::from_array(p.map(f64::from)))),
                );
                if mesh.positions.len() != base + count {
                    return Err(invalid("incomplete POSITION"));
                }
                bases.insert(accessor.index(), base as u32);
                base as u32
            };
            let indices = match reader.read_indices() {
                Some(values) => values.into_u32().collect::<Vec<_>>(),
                None if prim.indices().is_none() => (0..count as u32).collect(),
                None => return Err(invalid("invalid glTF indices")),
            };
            if indices.iter().any(|&v| v as usize >= count)
                || prim.attributes().any(|(_, a)| a.count() != count)
            {
                return Err(invalid("invalid glTF vertex range"));
            }
            let mut bad = BTreeSet::new();
            let normals = reader.read_normals().map(|ns| {
                ns.enumerate()
                    .map(|(i, n)| {
                        let source_normal = DVec3::from_array(n.map(f64::from));
                        let world_normal = normal_matrix.transform_vector3(source_normal);
                        if review.is_some() {
                            if (source_normal.length() - 1.).abs() > 1e-4
                                || !source_normal.is_finite()
                            {
                                bad.insert(i);
                            }
                            if normal_matrix == DMat4::IDENTITY && source_normal.is_finite() {
                                return source_normal;
                            }
                            world_normal.normalize_or_zero()
                        } else {
                            world_normal.normalize()
                        }
                    })
                    .collect::<Vec<_>>()
            });
            let colors = reader
                .read_colors(0)
                .map(|c| c.into_rgba_f32().collect::<Vec<_>>());
            if normals.is_none() && prim.get(&Semantic::Normals).is_some()
                || colors.is_none() && prim.get(&Semantic::Colors(0)).is_some()
            {
                return Err(invalid("invalid glTF attribute"));
            }
            let extras: Value = prim
                .extras()
                .as_ref()
                .and_then(|v| serde_json::from_str(v.get()).ok())
                .unwrap_or_default();
            let mut channels = BTreeMap::new();
            for (semantic, _) in prim.attributes() {
                if let Semantic::TexCoords(i) = semantic {
                    let name = extras["uv_channels"][i as usize]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("uv{i}"));
                    let values = reader
                        .read_tex_coords(i)
                        .ok_or_else(|| invalid("invalid TEXCOORD"))?
                        .into_f32()
                        .map(|uv| DVec2::from_array(uv.map(f64::from)))
                        .collect::<Vec<_>>();
                    uv_streams
                        .entry(name.clone())
                        .or_insert_with(|| vec![None; mesh.indices.len() * 3]);
                    if channels.insert(name, values).is_some() {
                        return Err(invalid("duplicate glTF UV channel"));
                    }
                }
            }
            let mat = prim.material();
            let mut slot = match extras["material_slot"]
                .as_str()
                .or(mat.name())
                .and_then(|s| MaterialSlotId::new(s).ok())
            {
                Some(id) => id,
                None => MaterialSlotId::new(
                    mat.index()
                        .map_or_else(|| "default".to_owned(), |i| format!("material_{i}")),
                )?,
            };
            let faces = triangles(prim.mode(), &indices)?;
            let mut refs = [ABSENT; 2];
            if let Some(layout) = review.as_deref_mut() {
                if prim.morph_targets().next().is_some()
                    || node.as_ref().is_some_and(|n| n.skin().is_some())
                {
                    return Err(invalid("use evaluated static geometry for asset review"));
                }
                if faces.is_empty() {
                    return Err(invalid("empty GLB primitive"));
                }
                let primitive = prim.index();
                let material = extras["material_slot"]
                    .as_str()
                    .or(mat.name())
                    .map(str::to_owned);
                if let Some(i) = mat.index() {
                    slot = MaterialSlotId::new(format!("slot_{i}"))?;
                }
                layout.surfaces.push(Surface {
                    first: mesh.indices.len(),
                    triangles: faces.len(),
                    part: part.clone(),
                    group: Some(
                        extras["group"]
                            .as_str()
                            .map_or_else(|| format!("primitive_{primitive}"), String::from),
                    ),
                    material,
                    material_index: mat.index(),
                    pivot: world.transform_point3(DVec3::ZERO),
                    placement: Some(PlacementInfo {
                        node: node_index,
                        name: name.map(str::to_owned),
                        mesh: source.index(),
                        primitive,
                        world,
                    }),
                });
                for (j, semantic) in [Semantic::TexCoords(0), Semantic::Normals]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(acc) = prim.get(&semantic) {
                        refs[j] = acc.index() as u32;
                        if attributes.insert((j, acc.index())) {
                            if j == 0 {
                                layout.uv_records += acc.count();
                            } else {
                                layout.normal_records += acc.count();
                            }
                        }
                    }
                }
            }
            materials.entry(slot.clone()).or_insert_with(|| {
                let pbr = mat.pbr_metallic_roughness();
                MaterialDef {
                    base_color: Some(pbr.base_color_factor().map(f64::from)),
                    metallic: Some(pbr.metallic_factor().into()),
                    roughness: Some(pbr.roughness_factor().into()),
                    emissive: Some(DVec3::from_array(mat.emissive_factor().map(f64::from))),
                    ..Default::default()
                }
            });
            if colors.is_some() && mesh.corner_colors.is_empty() {
                mesh.corner_colors.resize(mesh.indices.len() * 3, [1.; 4]);
            }
            for mut face in faces {
                if reflected && review.is_none() {
                    face.swap(1, 2);
                }
                let tri = face.map(|i| i + base);
                let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
                let cross = (b - a).cross(c - a);
                let flat = if review.is_some() {
                    cross.normalize_or_zero() * if reflected { -1. } else { 1. }
                } else {
                    cross
                        .try_normalize()
                        .ok_or_else(|| invalid("degenerate glTF face"))?
                };
                mesh.indices.push(tri);
                mesh.face_materials.push(slot.clone());
                for i in face.map(|v| v as usize) {
                    if let Some(layout) = review.as_deref_mut() {
                        layout.corner_refs.push(refs);
                        if bad.contains(&i) {
                            layout.invalid_normals.push(mesh.corner_normals.len());
                        }
                    }
                    mesh.corner_normals
                        .push(normals.as_ref().map_or(flat, |n| n[i]));
                    if colors.is_some() || !mesh.corner_colors.is_empty() {
                        mesh.corner_colors
                            .push(colors.as_ref().map_or([1.; 4], |c| c[i]));
                    }
                    for (name, stream) in &mut uv_streams {
                        stream.push(channels.get(name).map(|uv| uv[i]));
                    }
                }
            }
        }
    }
    let mut result = ImportedMesh::new(mesh, uv_streams)?;
    result.materials = materials;
    Ok(result)
}
