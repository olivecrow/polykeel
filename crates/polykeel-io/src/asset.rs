//! Immutable, ordered source data for QA and inspection. Surface labels never
//! decide connectivity. Keep them outside the IR's identifier restrictions.
use crate::{ImportedMesh, Result, invalid, read, read_indexed_mesh, relative_file};
use polykeel_core::{DMat4, DVec2, DVec3, MaterialSlotId};
use polykeel_mesh::TriMesh;
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Exact equality only. Merge signed zeros but preserve every finite coordinate.
pub fn point_key(point: DVec3) -> [u64; 3] {
    point
        .to_array()
        .map(|x| if x == 0. { 0 } else { x.to_bits() })
}

/// The absent index sentinel is distinct from every real attribute reference.
pub const ABSENT: u32 = u32::MAX;

/// Consecutive input triangles. A part or group can span many runs.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Surface {
    pub first: usize,
    pub triangles: usize,
    pub part: String,
    pub group: Option<String>,
    pub material: Option<String>,
    pub material_index: Option<usize>,
    pub pivot: DVec3,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<PlacementInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlacementInfo {
    pub node: Option<usize>,
    pub name: Option<String>,
    pub mesh: usize,
    pub primitive: usize,
    pub world: DMat4,
}

#[derive(Default, Debug)]
pub struct SourceLayout {
    pub format: &'static str,
    /// Join exact positions in the derived topology only, within each part.
    pub join_seams: bool,
    pub surfaces: Vec<Surface>,
    /// OBJ uses exact (vt, vn) indices. glTF uses accessor identity in
    /// combination with the placed position index. Absent = no authored data.
    pub corner_refs: Vec<[u32; 2]>,
    pub uv_records: usize,
    pub normal_records: usize,
    pub invalid_normals: Vec<usize>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct ReviewAsset {
    pub input: ImportedMesh,
    pub layout: SourceLayout,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexedSurface {
    pub first: usize,
    pub triangles: usize,
    pub part: Option<String>,
    pub group: Option<String>,
    pub material: Option<String>,
    pub material_index: Option<usize>,
    pub pivot: Option<DVec3>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Buffer<T> {
    File(PathBuf),
    Inline(Vec<T>),
}

/// Positions and triangle triplets may also be the existing binary files.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexedAsset {
    part: Option<String>,
    #[serde(default)]
    pivot: DVec3,
    positions: Buffer<DVec3>,
    #[serde(alias = "indices")]
    triangles: Buffer<[u32; 3]>,
    #[serde(default)]
    join_seams: bool,
    uvs: Option<Vec<DVec2>>,
    normals: Option<Vec<DVec3>>,
    corner_uvs: Option<Vec<DVec2>>,
    corner_normals: Option<Vec<DVec3>>,
    #[serde(default)]
    surfaces: Vec<IndexedSurface>,
}

fn stream<T: Copy>(
    mesh: &TriMesh,
    vertices: Option<Vec<T>>,
    corners: Option<Vec<T>>,
    name: &str,
) -> Result<Vec<T>> {
    match (vertices, corners) {
        (Some(values), None) if values.len() == mesh.positions.len() => Ok(mesh
            .indices
            .iter()
            .flatten()
            .map(|&i| values[i as usize])
            .collect()),
        (None, Some(values)) if values.len() == mesh.indices.len() * 3 => Ok(values),
        (None, None) => Ok(vec![]),
        _ => Err(invalid(format!(
            "supply one {name} per position OR one per corner"
        ))),
    }
}

impl IndexedAsset {
    pub fn read(mut self, manifest: Option<&Path>) -> Result<ReviewAsset> {
        let path = |p: PathBuf| match manifest {
            None => Ok(p),
            Some(base) => relative_file(
                base,
                p.to_str().ok_or_else(|| invalid("invalid buffer path"))?,
            ),
        };
        let mut mesh = match (self.positions, self.triangles) {
            (Buffer::File(p), Buffer::File(t)) => read_indexed_mesh(&path(p)?, &path(t)?)?,
            (Buffer::Inline(positions), Buffer::Inline(indices)) => TriMesh {
                positions,
                indices,
                ..Default::default()
            },
            _ => {
                return Err(invalid(
                    "positions and triangles must both be files or both be arrays",
                ));
            }
        };
        mesh.validate()?;
        let mut layout = SourceLayout {
            format: "indexed",
            join_seams: self.join_seams,
            ..Default::default()
        };
        let part = self.part.unwrap_or_else(|| "asset".into());
        let total = mesh.indices.len();
        if self.surfaces.is_empty() {
            self.surfaces.push(IndexedSurface {
                first: 0,
                triangles: total,
                part: None,
                group: None,
                material: None,
                material_index: None,
                pivot: None,
            });
        }
        let mut offset = 0;
        let mut slots = BTreeMap::new();
        for s in self.surfaces {
            if s.first != offset || s.triangles == 0 || s.triangles > total - offset {
                return Err(invalid(
                    "surface ranges must cover triangles in order without gaps or overlap",
                ));
            }
            let name = s.part.unwrap_or_else(|| part.clone());
            let pivot = s.pivot.unwrap_or(self.pivot);
            if name.trim().is_empty()
                || !pivot.is_finite()
                || s.group.as_ref().is_some_and(|g| g.trim().is_empty())
            {
                return Err(invalid("invalid surface identity or pivot"));
            }
            let next = slots.len();
            let slot = slots
                .entry((s.material.clone(), s.material_index))
                .or_insert(MaterialSlotId::new(format!("slot_{next}"))?);
            mesh.face_materials
                .extend(std::iter::repeat_n(slot.clone(), s.triangles));
            layout.surfaces.push(Surface {
                first: offset,
                triangles: s.triangles,
                part: name,
                group: s.group,
                material: s.material,
                material_index: s.material_index,
                pivot,
                placement: None,
            });
            offset += s.triangles;
        }
        if offset != total {
            return Err(invalid("surface ranges do not cover all triangles"));
        }
        layout.uv_records = self
            .uvs
            .as_ref()
            .or(self.corner_uvs.as_ref())
            .map_or(0, Vec::len);
        layout.normal_records = self
            .normals
            .as_ref()
            .or(self.corner_normals.as_ref())
            .map_or(0, Vec::len);
        let uv = stream(&mesh, self.uvs, self.corner_uvs, "UV")?;
        if !uv.is_empty() {
            mesh.corner_uvs.insert("uv0".into(), uv);
        }
        mesh.corner_normals = stream(&mesh, self.normals, self.corner_normals, "normal")?;
        let input = ImportedMesh::new(mesh, BTreeMap::new())?;
        Ok(ReviewAsset { input, layout })
    }
}

/// Retain the original decimal tokens for external coordinates only. Globally
/// changing the scene parser breaks geometry hashes of existing UV handoffs.
/// Path inputs and all non-asset methods skip this pass entirely.
pub fn exact_coordinates(bytes: &[u8], path: &[&str], target: &mut Value) -> Result<()> {
    type Fields<'a> = BTreeMap<String, &'a RawValue>;
    fn fill(source: &RawValue, value: &mut Value) -> Result<()> {
        match value {
            Value::Number(n) if n.is_f64() => {
                let x = source.get().parse::<f64>().map_err(invalid)?;
                *n = serde_json::Number::from_f64(x)
                    .ok_or_else(|| invalid("non-finite coordinate"))?;
            }
            Value::Array(items) => {
                let raw: Vec<&RawValue> = serde_json::from_str(source.get()).map_err(invalid)?;
                for (src, item) in raw.into_iter().zip(items) {
                    fill(src, item)?;
                }
            }
            Value::Object(fields) => {
                let raw: Fields = serde_json::from_str(source.get()).map_err(invalid)?;
                for (k, src) in raw {
                    if !matches!(k.as_str(), "triangles" | "indices")
                        && let Some(value) = fields.get_mut(&k)
                    {
                        fill(src, value)?;
                    }
                }
            }
            _ => (),
        }
        Ok(())
    }
    let mut source: &RawValue = serde_json::from_slice(bytes).map_err(invalid)?;
    for &key in path {
        let fields: Fields = serde_json::from_str(source.get()).map_err(invalid)?;
        source = fields
            .get(key)
            .copied()
            .ok_or_else(|| invalid("missing indexed source"))?;
    }
    fill(source, target)
}

/// Same readers as the modeling importer. No fit, pivot baking or repair.
pub fn read_review_asset(path: &Path) -> Result<ReviewAsset> {
    let mut layout = SourceLayout::default();
    let input = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "obj" => crate::obj_io::read_obj(path, Some(&mut layout))?,
        "glb" => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::gltf_io::read_scene(path, Some(&mut layout))
        }))
        .map_err(|_| invalid("invalid glTF data"))??,
        "json" => {
            let bytes = read(path)?;
            let mut data: Value = serde_json::from_slice(&bytes).map_err(invalid)?;
            exact_coordinates(&bytes, &[], &mut data)?;
            return serde_json::from_value::<IndexedAsset>(data)
                .map_err(invalid)?
                .read(Some(path));
        }
        _ => return Err(invalid("expected .obj, .glb or an indexed .json file")),
    };
    Ok(ReviewAsset { input, layout })
}
