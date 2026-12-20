use crate::{
    ABSENT, ExportMeshPart, ExportPreset, ExportRequest, ImportedMesh, Result, SourceLayout,
    Surface, invalid, read, relative_file,
    texture_io::{TextureTransform, albedo},
    types::normal,
    write,
};
use polykeel_core::*;
use polykeel_ir::{AxisConversion, MaterialDef, TextureBinding, TextureSlot};
use polykeel_mesh::{CornerAttr, PolyFace, PolyMesh, ProvenanceId, TriMesh};
use std::{
    collections::BTreeMap,
    fmt::Write,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct ObjExportStats {
    pub mtl_path: PathBuf,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub losses: Vec<String>,
}

pub(crate) fn basis(req: &ExportRequest) -> DMat4 {
    if req.axis_conversion != AxisConversion::Exporter {
        return DMat4::IDENTITY;
    }
    match req.preset {
        ExportPreset::Unity => DMat4::from_scale(DVec3::new(-1., 1., 1.)),
        ExportPreset::Unreal => DMat4::from_cols(
            (-100. * DVec3::Y).extend(0.),
            (100. * DVec3::Z).extend(0.),
            (100. * DVec3::X).extend(0.),
            DMat4::IDENTITY.w_axis,
        ),
        _ => DMat4::IDENTITY,
    }
}

#[derive(Default)]
struct ObjWriter {
    text: String,
    positions: usize,
    uvs: usize,
    normals: usize,
}

impl ObjWriter {
    fn mesh(
        &mut self,
        part: &ExportMeshPart,
        mesh: &TriMesh,
        world: DMat4,
        channel: Option<&str>,
        transform: Option<&TextureTransform>,
    ) -> Result<()> {
        let name = part.output_name();
        if name.is_empty() || name.contains(['\n', '\r', '#']) {
            return Err(invalid("invalid OBJ object name"));
        }
        writeln!(self.text, "o {name}").unwrap();
        for &p in &mesh.positions {
            let p = world.transform_point3(p);
            if !p.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            writeln!(self.text, "v {} {} {}", p.x, p.y, p.z).unwrap();
        }
        if let Some(channel) = channel {
            for &uv in &mesh.corner_uvs[channel] {
                let uv = transform.map_or(uv, |t| t.apply(uv));
                if !uv.is_finite() {
                    return Err(PolykeelError::NonFinite);
                }
                writeln!(self.text, "vt {} {}", uv.x, uv.y).unwrap();
            }
        }
        let inverse = world.inverse().transpose();
        for c in 0..mesh.indices.len() * 3 {
            let n = inverse
                .transform_vector3(normal(mesh, c)?)
                .try_normalize()
                .ok_or_else(|| invalid("invalid OBJ normal"))?;
            writeln!(self.text, "vn {} {} {}", n.x, n.y, n.z).unwrap();
        }
        let order = if world.determinant() < 0. {
            [0, 2, 1]
        } else {
            [0, 1, 2]
        };
        let mut last_slot = None;
        for (i, face) in mesh.indices.iter().enumerate() {
            let slot = part.slot(mesh, i);
            if last_slot != Some(slot) {
                writeln!(self.text, "usemtl {slot}").unwrap();
                last_slot = Some(slot);
            }
            self.text.push('f');
            for j in order {
                let v = self.positions + face[j] as usize + 1;
                let c = 3 * i + j + 1;
                let n = self.normals + c;
                if channel.is_some() {
                    write!(self.text, " {v}/{}/{n}", self.uvs + c).unwrap();
                } else {
                    write!(self.text, " {v}//{n}").unwrap();
                }
            }
            self.text.push('\n');
        }
        self.positions += mesh.positions.len();
        self.normals += mesh.indices.len() * 3;
        if channel.is_some() {
            self.uvs += mesh.indices.len() * 3;
        }
        Ok(())
    }
}

/// Handoff meshes preserve local positions and exact face and corner order.
pub(crate) fn write_local(part: &ExportMeshPart, mesh: &TriMesh, path: &Path) -> Result<()> {
    let mut writer = ObjWriter::default();
    writer.mesh(
        part,
        mesh,
        DMat4::IDENTITY,
        part.channels(mesh).first().copied(),
        None,
    )?;
    write(path, writer.text)
}

pub(crate) fn obj_uv<'a>(
    part: &ExportMeshPart,
    channels: &[&'a str],
) -> Result<(Option<&'a str>, Option<TextureTransform>)> {
    if channels.is_empty() {
        return Ok((None, None));
    }
    let transform = part
        .material
        .textures
        .get(&TextureSlot::Albedo)
        .map(|b| TextureTransform::read(b, channels.len()))
        .transpose()?
        .flatten();
    let selected = transform
        .as_ref()
        .and_then(|t| t.tex_coord)
        .unwrap_or(part.albedo_channel(channels)?);
    Ok((Some(channels[selected]), transform))
}

pub fn export_obj(
    parts: &[ExportMeshPart],
    req: &ExportRequest,
    obj_path: &Path,
) -> Result<ObjExportStats> {
    if parts.is_empty() {
        return Err(invalid("no mesh parts"));
    }
    let mtl_path = obj_path.with_extension("mtl");
    let library = mtl_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("invalid MTL filename"))?;
    if obj_path == mtl_path || library.contains(['\r', '\n', '#']) {
        return Err(invalid("invalid OBJ path"));
    }
    let mut writer = ObjWriter::default();
    writeln!(writer.text, "mtllib {library}").unwrap();
    let mut materials = BTreeMap::new();
    let mut losses = vec![
        "OBJ flattens hierarchy, instancing and pivots".into(),
        "OBJ has no unit or tangent metadata".into(),
    ];
    for part in parts {
        let mesh = &part.mesh;
        part.validate(mesh)?;
        part.pivot(req)?;
        let channels = part.channels(mesh);
        let (selected, transform) = obj_uv(part, &channels)?;
        let [r, g, b, a] = part.material.base_color.unwrap_or([1.; 4]);
        let mut mtl = format!("Kd {r} {g} {b}\nd {a}\n");
        if let Some((_, image)) = albedo(&part.material, &mut losses)? {
            if channels.is_empty() {
                losses.push(format!(
                    "{}: albedo omitted without exportable UVs",
                    part.part_id
                ));
            } else {
                writeln!(mtl, "map_Kd {}", image.copy_relative(obj_path)?).unwrap();
            }
        }
        if !mesh.corner_colors.is_empty() {
            losses.push(format!("{}: vertex colors omitted", part.part_id));
        }
        if part.material.metallic.is_some()
            || part.material.roughness.is_some()
            || part.material.emissive.is_some()
        {
            losses.push(format!(
                "{}: metallic, roughness and emissive factors omitted",
                part.part_id
            ));
        }
        for name in channels {
            if Some(name) != selected {
                losses.push(format!("{}: secondary UV {name} omitted", part.part_id));
            }
        }
        for slot in part.slots(mesh)? {
            if materials
                .insert(slot, mtl.clone())
                .is_some_and(|prev| prev != mtl)
            {
                return Err(invalid("conflicting definitions for one material slot"));
            }
        }
        writer.mesh(
            part,
            mesh,
            basis(req) * part.transform.matrix()?,
            selected,
            transform.as_ref(),
        )?;
    }
    let mut library = String::new();
    for (slot, body) in materials {
        writeln!(library, "newmtl {slot}\n{body}").unwrap();
    }
    write(&mtl_path, library)?;
    write(obj_path, writer.text)?;
    Ok(ObjExportStats {
        mtl_path,
        vertex_count: writer.positions,
        triangle_count: writer.normals / 3,
        losses,
    })
}

fn index(token: &str, len: usize) -> Result<usize> {
    let value = token.parse::<i64>().map_err(invalid)?;
    let i = if value < 0 {
        len as i64 + value
    } else {
        value - 1
    };
    if i < 0 || i as usize >= len {
        return Err(invalid("OBJ index out of range"));
    }
    Ok(i as usize)
}

fn number(value: Option<&str>) -> Result<f64> {
    let v = value
        .ok_or_else(|| invalid("missing OBJ value"))?
        .parse::<f64>()
        .map_err(invalid)?;
    if !v.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    Ok(v)
}

fn material_path(
    base: &Path,
    name: &str,
    review: Option<&mut SourceLayout>,
) -> Result<Option<PathBuf>> {
    if let Some(layout) = review {
        let file = crate::companion(base, name)?;
        if file.is_none() {
            layout
                .warnings
                .push(format!("Missing material dependency: {name}"));
        }
        Ok(file)
    } else {
        relative_file(base, name).map(Some)
    }
}

fn read_mtl(
    path: &Path,
    materials: &mut BTreeMap<String, MaterialDef>,
    mut review: Option<&mut SourceLayout>,
) -> Result<()> {
    let text = String::from_utf8(read(path)?).map_err(invalid)?;
    let mut current = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let value = rest.trim();
        if key == "newmtl" {
            current = Some(materials.entry(value.to_owned()).or_default());
            continue;
        }
        let Some(material) = current.as_deref_mut() else {
            continue;
        };
        let mut args = value.split_whitespace();
        match key {
            "Kd" => {
                let rgb = [
                    number(args.next())?,
                    number(args.next())?,
                    number(args.next())?,
                ];
                material.base_color.get_or_insert([1.; 4])[..3].copy_from_slice(&rgb);
            }
            "d" => material.base_color.get_or_insert([1.; 4])[3] = number(args.next())?,
            "map_Kd" if !value.starts_with('-') => {
                let Some(file) = material_path(path, value, review.as_deref_mut())? else {
                    continue;
                };
                material.textures.insert(
                    TextureSlot::Albedo,
                    TextureBinding {
                        uri: Some(file.to_string_lossy().into_owned()),
                        uv_channel: Some("uv0".into()),
                        ..Default::default()
                    },
                );
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn import_obj(path: &Path) -> Result<ImportedMesh> {
    read_obj(path, None)
}

// Triangular sources already have an authoritative order. Retain invalid
// triangles for QA. Authored n-gons still use the polygon triangulator.
fn review_corners(vertices: &[DVec3], face: &PolyFace, out: &mut Vec<[usize; 3]>) -> Result<()> {
    out.clear();
    if face.vertices.len() == 3 {
        out.push([0, 1, 2]);
        return Ok(());
    }
    face.check_indices(vertices.len())?;
    let points = face
        .vertices
        .iter()
        .map(|&i| vertices[i as usize])
        .collect();
    let mut local = face.clone();
    local.vertices = (0..face.vertices.len() as u32).collect();
    let tri = PolyMesh {
        vertices: points,
        faces: vec![local],
        ..Default::default()
    }
    .to_trimesh()?;
    out.extend(tri.indices.iter().map(|t| t.map(|x| x as usize)));
    Ok(())
}

pub(crate) fn read_obj(path: &Path, mut review: Option<&mut SourceLayout>) -> Result<ImportedMesh> {
    let text = String::from_utf8(read(path)?).map_err(invalid)?;
    let mut poly = PolyMesh::default();
    let mut ordered = TriMesh::default();
    let mut surface = Surface {
        part: "asset".into(),
        ..Default::default()
    };
    let mut label_changed = true;
    let mut triangles = Vec::new();
    let mut refs = Vec::new();
    let mut scratch: Option<PolyFace> = None;
    let mut source_face = 0;
    let mut material_ids = BTreeMap::new();
    let mut ordered_uvs = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut face_uvs = Vec::new();
    let mut slot = MaterialSlotId::new("default")?;
    let mut names = BTreeMap::new();
    let mut materials = BTreeMap::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        match words.next() {
            Some(kind @ ("o" | "g")) if review.is_some() => {
                let label = line[kind.len()..].trim();
                if kind == "o" {
                    surface.part = if label.is_empty() {
                        "asset".into()
                    } else {
                        label.to_owned()
                    };
                } else {
                    surface.group = (!label.is_empty() && label != "off").then(|| label.to_owned());
                }
                label_changed = true;
            }
            Some("mtllib") => {
                if let Some(mtl) =
                    material_path(path, line["mtllib".len()..].trim(), review.as_deref_mut())?
                {
                    read_mtl(&mtl, &mut materials, review.as_deref_mut())?;
                }
            }
            Some(kind @ ("v" | "vn")) => {
                let p = DVec3::new(
                    number(words.next())?,
                    number(words.next())?,
                    number(words.next())?,
                );
                if kind == "vn" {
                    normals.push(if review.is_some() {
                        p
                    } else {
                        p.try_normalize()
                            .ok_or_else(|| invalid("zero OBJ normal"))?
                    });
                } else {
                    poly.vertices.push(p);
                }
            }
            Some("vt") => uvs.push(DVec2::new(
                number(words.next())?,
                number(words.next().or(Some("0")))?,
            )),
            Some("usemtl") => {
                let name = line["usemtl".len()..].trim().to_owned();
                if name.is_empty() {
                    return Err(invalid("missing OBJ material"));
                }
                scratch = None;
                let next = names.len();
                if review.is_some() {
                    surface.material_index =
                        Some(*material_ids.entry(name.clone()).or_insert(next));
                    surface.material = Some(name.clone());
                    label_changed = true;
                }
                slot = names
                    .entry(name.clone())
                    .or_insert(if review.is_some() {
                        MaterialSlotId::new(format!("slot_{next}"))?
                    } else {
                        MaterialSlotId::new(name)
                            .or_else(|_| MaterialSlotId::new(format!("material_{next}")))?
                    })
                    .clone();
            }
            Some("f") => {
                // Review streams straight to triangles. Reuse the temporary
                // loop, including its allocation, across adjacent OBJ faces.
                let mut face = scratch.take().unwrap_or_else(|| PolyFace {
                    vertices: Vec::with_capacity(4),
                    corners: Vec::new(),
                    material_slot: slot.clone(),
                    face_group: None,
                    provenance: ProvenanceId(0),
                });
                let mut coords = Vec::new();
                refs.clear();
                for word in words {
                    let mut fields = word.split('/');
                    let v = index(fields.next().unwrap_or(""), poly.vertices.len())?;
                    face.vertices.push(u32::try_from(v).map_err(invalid)?);
                    let uv = fields
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(|s| index(s, uvs.len()))
                        .transpose()?;
                    let n = fields
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(|s| index(s, normals.len()))
                        .transpose()?;
                    if fields.next().is_some() {
                        return Err(invalid("invalid OBJ face"));
                    }
                    if review.is_some() {
                        refs.push([
                            uv.map_or(ABSENT, |i| i as u32),
                            n.map_or(ABSENT, |i| i as u32),
                        ]);
                        continue;
                    }
                    coords.push(uv.map(|i| uvs[i]));
                    face.corners.push(CornerAttr {
                        normal: n.map(|i| normals[i]),
                        ..Default::default()
                    });
                }
                if let Some(layout) = review.as_deref_mut() {
                    review_corners(&poly.vertices, &face, &mut triangles)?;
                    if label_changed {
                        surface.first = ordered.indices.len();
                        layout.surfaces.push(surface.clone());
                        label_changed = false;
                    }
                    layout.surfaces.last_mut().unwrap().triangles += triangles.len();
                    for &corners in &triangles {
                        let idx = corners.map(|j| face.vertices[j]);
                        let mut normal = None;
                        ordered.indices.push(idx);
                        ordered.face_materials.push(slot.clone());
                        ordered.sources.push(polykeel_mesh::TriangleSource {
                            face: source_face,
                            corners: corners.map(|i| i as u32),
                        });
                        for j in corners {
                            let [u, n] = refs[j];
                            layout.corner_refs.push([u, n]);
                            ordered_uvs.push((u != ABSENT).then(|| uvs[u as usize]));
                            ordered.corner_normals.push(if n != ABSENT {
                                normals[n as usize]
                            } else {
                                *normal.get_or_insert_with(|| {
                                    let [a, b, c] = idx.map(|i| poly.vertices[i as usize]);
                                    (b - a).cross(c - a).normalize_or_zero()
                                })
                            });
                        }
                    }
                    source_face += 1;
                    face.vertices.clear();
                    scratch = Some(face);
                } else {
                    poly.faces.push(face);
                    face_uvs.push(coords);
                }
            }
            _ => {}
        }
    }
    let mut streams = BTreeMap::new();
    let mesh = if let Some(layout) = review {
        layout.format = "obj";
        layout.uv_records = uvs.len();
        layout.normal_records = normals.len();
        ordered.positions = poly.vertices;
        if ordered_uvs.iter().any(Option::is_some) {
            streams.insert("uv0".into(), ordered_uvs);
        }
        ordered
    } else {
        let mut mesh = poly.to_trimesh()?;
        mesh.face_provenance.clear();
        if face_uvs.iter().flatten().any(Option::is_some) {
            let uv = mesh
                .sources
                .iter()
                .flat_map(|s| s.corners.map(|c| face_uvs[s.face as usize][c as usize]))
                .collect();
            streams.insert("uv0".into(), uv);
        }
        mesh
    };
    let mut result = ImportedMesh::new(mesh, streams)?;
    for (name, slot) in names {
        if let Some(def) = materials.remove(&name) {
            result.materials.insert(slot, def);
        }
    }
    Ok(result)
}
