//! Read exactly the flat, indexed GLB layout written by export_glb.
//! Unlike the general importer, retain accessor sharing, part IDs and bad
//! attribute values. Never load referenced images, sidecars or other files.
use crate::{Result, invalid, read};
use polykeel_core::{DVec3, PartId};
use polykeel_mesh::TriMesh;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

#[derive(Debug)]
pub struct GlbInventory {
    pub file_bytes: usize,
    pub geometry_bytes: usize,
    pub stored_vertices: usize,
    pub stored_triangles: usize,
    pub placements: BTreeMap<String, Placement>,
    pub meshes: Vec<StoredMesh>,
}

#[derive(Debug)]
pub struct Placement {
    pub mesh: usize,
    pub valid_transform: bool,
}

#[derive(Debug, Default)]
pub struct StoredMesh {
    /// Equal f32 positions joined for topology only. No positional tolerance.
    pub topology: TriMesh,
    pub split_vertices: usize,
    pub triangles: usize,
    pub uv_channels: BTreeSet<String>,
    pub issues: BTreeMap<&'static str, usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    asset: Value,
    scene: usize,
    scenes: Vec<Scene>,
    nodes: Vec<Node>,
    meshes: Vec<Mesh>,
    #[serde(default)]
    materials: Vec<Value>,
    #[serde(default)]
    textures: Vec<Value>,
    #[serde(default)]
    images: Vec<Value>,
    #[serde(default)]
    samplers: Vec<Value>,
    buffers: Vec<Value>,
    accessors: Vec<Accessor>,
    buffer_views: Vec<View>,
}
#[derive(Deserialize)]
struct Scene {
    nodes: Vec<usize>,
}
#[derive(Deserialize)]
struct Node {
    extras: NodeId,
    mesh: usize,
    #[serde(default)]
    children: Vec<usize>,
    matrix: Option<Value>,
    translation: [f64; 3],
    rotation: [f64; 4],
    scale: [f64; 3],
}
#[derive(Deserialize)]
struct NodeId {
    part_id: PartId,
}
#[derive(Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}
#[derive(Deserialize)]
struct Primitive {
    mode: Option<u32>,
    indices: usize,
    attributes: BTreeMap<String, usize>,
    material: Option<usize>,
    targets: Option<Value>,
    #[serde(default)]
    extras: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
    sparse: Option<Value>,
}

struct Reader<'a> {
    root: &'a Root,
    bin: &'a [u8],
    views: BTreeSet<usize>,
    positions: BTreeSet<usize>,
    indices: BTreeSet<usize>,
}

impl<'a> Reader<'a> {
    fn stream<const N: usize>(&mut self, id: usize) -> Result<&'a [[u8; N]]> {
        let bad = || invalid(format!("unsupported or incomplete GLB accessor {id}"));
        let a = self.root.accessors.get(id).ok_or_else(bad)?;
        let v = self.root.buffer_views.get(a.buffer_view).ok_or_else(bad)?;
        let end = v.byte_offset.checked_add(v.byte_length).ok_or_else(bad)?;
        let bytes = self.bin.get(v.byte_offset..end).ok_or_else(bad)?;
        let expected = match N {
            4 => ("SCALAR", 5125),
            8 => ("VEC2", 5126),
            12 => ("VEC3", 5126),
            16 => ("VEC4", 5126),
            _ => unreachable!(),
        };
        if (a.kind.as_str(), a.component_type) != expected
            || a.count == 0
            || a.count.checked_mul(N) != Some(bytes.len())
            || a.byte_offset != 0
            || a.sparse.is_some()
            || v.buffer != 0
            || v.byte_stride.is_some()
            || !v.byte_offset.is_multiple_of(4)
        {
            return Err(bad());
        }
        self.views.insert(a.buffer_view);
        Ok(bytes.as_chunks::<N>().0)
    }

    // Validate every reference in the exported albedo chain, without opening URIs.
    fn texture(&self, info: &Value) -> Option<()> {
        let index = |v: &Value| usize::try_from(v.as_u64()?).ok();
        let texture = self.root.textures.get(index(&info["index"])?)?;
        if let Some(sampler) = texture.get("sampler") {
            self.root.samplers.get(index(sampler)?)?;
        }
        let image = self.root.images.get(index(&texture["source"])?)?;
        match (image.get("bufferView"), image.get("uri")) {
            (Some(id), None) => {
                let view = self.root.buffer_views.get(index(id)?)?;
                let end = view.byte_offset.checked_add(view.byte_length)?;
                (view.buffer == 0
                    && view.byte_length > 0
                    && end <= self.bin.len()
                    && image["mimeType"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("image/")))
                .then_some(())
            }
            (None, Some(uri)) => (!uri.as_str()?.trim().is_empty()).then_some(()),
            _ => None,
        }
    }

    fn mesh(&mut self, mesh: &Mesh) -> Result<StoredMesh> {
        let mut result = StoredMesh::default();
        let prim = mesh
            .primitives
            .first()
            .ok_or_else(|| invalid("empty GLB mesh"))?;
        let attrs = &prim.attributes;
        // Never certify a geometry budget with uncounted attribute streams.
        for name in attrs.keys() {
            if !matches!(name.as_str(), "POSITION" | "NORMAL" | "COLOR_0")
                && !name.starts_with("TEXCOORD_")
            {
                return Err(invalid(format!(
                    "unsupported GLB attribute {name}, re-export from PolyKeel"
                )));
            }
        }
        let position = *attrs
            .get("POSITION")
            .ok_or_else(|| invalid("missing POSITION"))?;
        let positions = self.stream::<12>(position)?;
        self.positions
            .insert(self.root.accessors[position].buffer_view);
        result.split_vertices = positions.len();
        let mut ids = HashMap::new();
        let mut joined = Vec::with_capacity(positions.len());
        for p in positions {
            let point = floats3(p);
            if !point.is_finite() {
                result.issue("INVALID_POSITION", 1);
            }
            let bits = point
                .to_array()
                .map(|x| if x == 0. { 0 } else { x.to_bits() });
            let index = *ids.entry(bits).or_insert_with(|| {
                let id = result.topology.positions.len() as u32;
                result.topology.positions.push(point);
                id
            });
            joined.push(index);
        }
        if let Some(&id) = attrs.get("NORMAL") {
            let normals = self.stream::<12>(id)?;
            result.issue(
                "INVALID_NORMAL",
                normals.len().abs_diff(positions.len())
                    + normals
                        .iter()
                        .filter(|p| {
                            let n = floats3(p);
                            !n.is_finite() || (n.length() - 1.).abs() > 1e-4
                        })
                        .count(),
            );
        } else {
            result.issue("MISSING_NORMAL", 1);
        }
        if let Some(&id) = attrs.get("COLOR_0") {
            let colors = self.stream::<16>(id)?;
            result.issue(
                "INVALID_COLOR",
                colors.len().abs_diff(positions.len())
                    + colors
                        .iter()
                        .filter(|c| {
                            c.as_chunks::<4>()
                                .0
                                .iter()
                                .any(|v| !(0.0..=1.0).contains(&f32::from_le_bytes(*v)))
                        })
                        .count(),
            );
        }
        let channels = prim.extras["uv_channels"]
            .as_array()
            .ok_or_else(|| invalid("missing PolyKeel uv_channels metadata"))?;
        for (i, channel) in channels.iter().enumerate() {
            let Some(name) = channel.as_str().filter(|s| !s.is_empty()) else {
                result.issue("INVALID_UV_CHANNEL", 1);
                continue;
            };
            let Some(&id) = attrs.get(&format!("TEXCOORD_{i}")) else {
                result.issue("MISSING_UV_STREAM", 1);
                continue;
            };
            if !result.uv_channels.insert(name.to_owned()) {
                result.issue("INVALID_UV_CHANNEL", 1);
            }
            let uv = self.stream::<8>(id)?;
            result.issue(
                "INVALID_UV",
                uv.len().abs_diff(positions.len())
                    + uv.iter()
                        .filter(|p| {
                            p.as_chunks::<4>()
                                .0
                                .iter()
                                .any(|v| !f32::from_le_bytes(*v).is_finite())
                        })
                        .count(),
            );
        }
        if attrs.keys().filter(|k| k.starts_with("TEXCOORD_")).count() != channels.len() {
            result.issue("INVALID_UV_CHANNEL", 1);
        }
        for p in &mesh.primitives {
            if p.targets.is_some() {
                return Err(invalid("expected a static GLB without morph targets"));
            }
            if p.attributes != *attrs || p.mode.unwrap_or(4) != 4 {
                return Err(invalid(
                    "expected shared attributes and indexed triangles per PolyKeel mesh",
                ));
            }
            if p.extras["uv_channels"] != prim.extras["uv_channels"] {
                result.issue("INVALID_UV_CHANNEL", 1);
            }
            let material = p.material.and_then(|i| self.root.materials.get(i));
            let slot = p.extras["material_slot"].as_str();
            if slot.is_none() || material.and_then(|m| m["name"].as_str()) != slot {
                result.issue("INVALID_MATERIAL", 1);
            }
            if let Some(info) =
                material.and_then(|m| m["pbrMetallicRoughness"].get("baseColorTexture"))
            {
                if self.texture(info).is_none() {
                    result.issue("INVALID_TEXTURE", 1);
                }
                let uv = info["extensions"]["KHR_texture_transform"]
                    .get("texCoord")
                    .or_else(|| info.get("texCoord"));
                if uv
                    .map_or(Some(0), Value::as_u64)
                    .is_none_or(|n| n >= channels.len() as u64)
                {
                    result.issue("INVALID_MATERIAL_UV", 1);
                }
            }
            let indices = self.stream::<4>(p.indices)?;
            self.indices
                .insert(self.root.accessors[p.indices].buffer_view);
            if !indices.len().is_multiple_of(3) {
                return Err(invalid("incomplete GLB triangle"));
            }
            result.triangles += indices.len() / 3;
            for triple in indices.as_chunks::<3>().0 {
                let tri = triple.map(|v| joined.get(u32::from_le_bytes(v) as usize).copied());
                if let [Some(a), Some(b), Some(c)] = tri {
                    result.topology.indices.push([a, b, c]);
                } else {
                    result.issue("INVALID_INDEX", 1);
                }
            }
        }
        Ok(result)
    }

    fn bytes(&self, views: &BTreeSet<usize>) -> Result<usize> {
        // Distinct view IDs may point at exactly the same bytes. Partial overlaps
        // cannot be attributed to whole stored vertices in this layout.
        let ranges = views
            .iter()
            .map(|&id| {
                let v = &self.root.buffer_views[id];
                (v.byte_offset, v.byte_offset + v.byte_length)
            })
            .collect::<BTreeSet<_>>();
        let mut total = 0;
        let mut last = 0;
        for (start, end) in ranges {
            if start < last {
                return Err(invalid("partially overlapping GLB geometry streams"));
            }
            total += end - start;
            last = end;
        }
        Ok(total)
    }
}

fn floats3(data: &[u8; 12]) -> DVec3 {
    let [a, b, c] = data.as_chunks::<4>().0 else {
        unreachable!()
    };
    DVec3::from_array([a, b, c].map(|v| f32::from_le_bytes(*v) as f64))
}

impl StoredMesh {
    fn issue(&mut self, code: &'static str, count: usize) {
        if count != 0 {
            *self.issues.entry(code).or_default() += count;
        }
    }
}

pub fn read_export_glb(path: &Path) -> Result<GlbInventory> {
    let data = read(path)?;
    let glb = gltf::Glb::from_slice(&data).map_err(invalid)?;
    let root: Root = serde_json::from_slice(&glb.json).map_err(invalid)?;
    let bin = glb.bin.ok_or_else(|| invalid("missing GLB binary chunk"))?;
    let length = root
        .buffers
        .first()
        .and_then(|b| b["byteLength"].as_u64())
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| invalid("missing GLB buffer length"))?;
    if glb.header.version != 2
        || root.asset["version"] != "2.0"
        || glb.header.length as usize != data.len()
        || root.buffers.len() != 1
        || root.buffers[0].get("uri").is_some()
        || length > bin.len()
        || bin.len() - length > 3
        || bin[length..].iter().any(|&b| b != 0)
    {
        return Err(invalid("expected one complete embedded PolyKeel buffer"));
    }
    let scene = root
        .scenes
        .get(root.scene)
        .ok_or_else(|| invalid("no default scene"))?;
    let mut placements = BTreeMap::new();
    for &index in &scene.nodes {
        let n = root
            .nodes
            .get(index)
            .ok_or_else(|| invalid("invalid node index"))?;
        if n.mesh >= root.meshes.len() || !n.children.is_empty() || n.matrix.is_some() {
            return Err(invalid("expected flat TRS nodes referencing stored meshes"));
        }
        let valid_transform = !n.scale.contains(&0.)
            && n.translation.iter().chain(&n.scale).all(|v| v.is_finite())
            && (n.rotation.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1e-4;
        if placements
            .insert(
                n.extras.part_id.to_string(),
                Placement {
                    mesh: n.mesh,
                    valid_transform,
                },
            )
            .is_some()
        {
            return Err(invalid("ambiguous GLB part IDs"));
        }
    }
    if placements.is_empty() {
        return Err(invalid("empty GLB scene"));
    }
    let mut reader = Reader {
        root: &root,
        bin: &bin[..length],
        views: BTreeSet::new(),
        indices: BTreeSet::new(),
        positions: BTreeSet::new(),
    };
    let meshes = root
        .meshes
        .iter()
        .map(|m| reader.mesh(m))
        .collect::<Result<_>>()?;
    Ok(GlbInventory {
        file_bytes: data.len(),
        geometry_bytes: reader.bytes(&reader.views)?,
        stored_triangles: reader.bytes(&reader.indices)? / 12,
        stored_vertices: reader.bytes(&reader.positions)? / 12,
        placements,
        meshes,
    })
}
