use crate::{
    ExportMeshPart, Result, invalid, obj_io::write_local, publish::Stage, read, relative_file,
    types::coordinates,
};
use polykeel_core::*;
use polykeel_ir::*;
use polykeel_mesh::TriMesh;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

#[derive(Clone, Debug)]
pub struct LoadedUvAttachment {
    pub manifest: UvAttachment,
    /// Source row to destination triangle corner, before reordering.
    pub corner_map: Vec<u32>,
    pub corner_mapping_hash: ContentHash,
    pub uvs: Vec<DVec2>,
}

#[derive(Clone, Debug)]
pub struct BakePairInput<'a> {
    pub pair_id: &'a str,
    pub high: &'a ExportMeshPart,
    pub low: &'a ExportMeshPart,
    /// In the Low part's local frame.
    pub cage: Option<&'a TriMesh>,
}

pub fn export_uv_handoff(
    part: &ExportMeshPart,
    mesh: &TriMesh,
    out_dir: &Path,
) -> Result<UvHandoffExport> {
    part.validate(mesh)?;
    let stage = Stage::new(out_dir)?;
    write_local(part, mesh, &stage.dir.join("mesh.obj"))?;
    #[derive(serde::Serialize)]
    struct Corner<'a> {
        corner: u32,
        vertex: u32,
        source_face: u32,
        source_corner: u32,
        material_slot: &'a str,
        face_group: Option<&'a FaceGroupId>,
    }
    let channels = part.channels(mesh);
    let uvs: BTreeMap<_, _> = channels
        .iter()
        .map(|&name| (name, &mesh.corner_uvs[name]))
        .collect();
    let mut file =
        BufWriter::new(File::create(stage.dir.join("corner_map.json")).map_err(invalid)?);
    file.write_all(br#"{"uv_channels":"#).map_err(invalid)?;
    serde_json::to_writer(&mut file, &uvs).map_err(invalid)?;
    file.write_all(br#","corners":["#).map_err(invalid)?;
    for (face, tri) in mesh.indices.iter().enumerate() {
        for (i, &index) in tri.iter().enumerate() {
            let source = mesh.sources.get(face);
            let corner = (3 * face + i) as u32;
            if corner > 0 {
                file.write_all(b",").map_err(invalid)?;
            }
            serde_json::to_writer(
                &mut file,
                &Corner {
                    corner,
                    vertex: index,
                    source_face: source.map_or(face as u32, |s| s.face),
                    source_corner: source.map_or(i as u32, |s| s.corners[i]),
                    material_slot: part.slot(mesh, face),
                    face_group: mesh.face_groups.get(face).and_then(Option::as_ref),
                },
            )
            .map_err(invalid)?;
        }
    }
    file.write_all(b"]}").map_err(invalid)?;
    file.flush().map_err(invalid)?;
    drop(file);
    let external = channels
        .iter()
        .filter(|&&name| !part.authored_uv_channels.iter().any(|n| n == name))
        .map(|s| s.to_string())
        .collect();
    let manifest = UvHandoffExport {
        schema_version: 1,
        kind: UvExportKind::UvHandoffExport,
        asset_id: part.part_id.to_string(),
        part_id: part.part_id.clone(),
        variant: part.variant,
        geometry_hash: part.geometry_hash,
        topology_hash: part.topology_hash,
        corner_count: mesh.indices.len() as u64 * 3,
        mesh_path: stage.relative("mesh.obj"),
        corner_map_path: stage.relative("corner_map.json"),
        material_slots: part.slots(mesh)?,
        feature_groups: Vec::new(),
        uv_seam_edges: None,
        hard_edges: None,
        existing_uv_channels: Some(external),
        authored_uv_channels: Some(part.authored_uv_channels.clone()),
        extensions: BTreeMap::from([
            ("outputs".into(), json!(stage.outputs()?)),
            ("coordinates".into(), json!(coordinates())),
        ]),
    };
    stage.commit(&manifest, &out_dir.join("uv_handoff_export.json"))?;
    Ok(manifest)
}

fn read_map(path: &Path, map: &CornerMap) -> Result<Vec<u32>> {
    #[derive(serde::Deserialize)]
    struct Record {
        corner: u32,
    }
    #[derive(serde::Deserialize)]
    struct Map {
        corners: Vec<Record>,
    }
    match map {
        CornerMap::Indices(indices) => Ok(indices.clone()),
        CornerMap::Path(name) => {
            let bytes = read(&relative_file(path, name)?)?;
            if name.ends_with(".bin") {
                if !bytes.len().is_multiple_of(4) {
                    return Err(invalid("truncated corner map"));
                }
                return Ok(bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_le_bytes)
                    .collect());
            }
            if bytes.trim_ascii_start().starts_with(b"[") {
                return serde_json::from_slice(&bytes).map_err(invalid);
            }
            let map: Map = serde_json::from_slice(&bytes).map_err(invalid)?;
            Ok(map.corners.into_iter().map(|c| c.corner).collect())
        }
    }
}

fn read_uvs(path: &Path, data: &UvData) -> Result<Vec<DVec2>> {
    match data {
        UvData::Inline(values) => Ok(values.clone()),
        UvData::Path(name) => {
            let bytes = read(&relative_file(path, name)?)?;
            if name.ends_with(".json") {
                return serde_json::from_slice(&bytes).map_err(invalid);
            }
            let (pairs, extra) = bytes.as_chunks::<8>();
            if !extra.is_empty() {
                return Err(invalid("truncated float32x2 stream"));
            }
            Ok(pairs
                .iter()
                .map(|v| {
                    let [x, y] = v.as_chunks::<4>().0.try_into().unwrap();
                    DVec2::new(f32::from_le_bytes(x) as f64, f32::from_le_bytes(y) as f64)
                })
                .collect())
        }
    }
}

/// A part-only key targets the default variant. Use the explicit variant loader for High/Low.
pub fn load_uv_attachment(
    path: &Path,
    expected_part_id: &PartId,
    expected_geom_hash: ContentHash,
    expected_topo_hash: ContentHash,
    expected_corner_count: impl TryInto<usize>,
) -> Result<LoadedUvAttachment> {
    load_uv_attachment_for_variant(
        path,
        expected_part_id,
        Variant::Default,
        expected_geom_hash,
        expected_topo_hash,
        expected_corner_count,
    )
}

pub fn load_uv_attachment_for_variant(
    path: &Path,
    expected_part_id: &PartId,
    variant: Variant,
    expected_geom_hash: ContentHash,
    expected_topo_hash: ContentHash,
    expected_corner_count: impl TryInto<usize>,
) -> Result<LoadedUvAttachment> {
    let load = || {
        let manifest: UvAttachment = serde_json::from_slice(&read(path)?).map_err(invalid)?;
        if &manifest.part_id != expected_part_id
            || manifest.variant != variant
            || manifest.source_geometry_hash != expected_geom_hash
            || manifest.source_topology_hash != expected_topo_hash
        {
            return Err(invalid("source part, variant or hashes differ"));
        }
        let count = expected_corner_count
            .try_into()
            .map_err(|_| invalid("invalid corner count"))?;
        let corner_map = read_map(path, &manifest.corner_map)?;
        let data = read_uvs(path, &manifest.data)?;
        if count == 0 || corner_map.len() != count || data.len() != count {
            return Err(invalid("incomplete corner stream"));
        }
        let mut uvs = vec![DVec2::NAN; count];
        for (&corner, uv) in corner_map.iter().zip(data) {
            let value = uvs
                .get_mut(corner as usize)
                .ok_or_else(|| invalid(format!("invalid corner {corner}")))?;
            if value.is_finite() || !uv.as_vec2().is_finite() {
                return Err(invalid(format!("duplicate or non-finite corner {corner}")));
            }
            *value = uv;
        }
        // Hash the actual remap as little-endian u32, independent of JSON formatting.
        let bytes: Vec<_> = corner_map.iter().flat_map(|i| i.to_le_bytes()).collect();
        let corner_mapping_hash = ContentHash::from_bytes(&bytes);
        if manifest
            .corner_mapping_hash
            .is_some_and(|hash| hash != corner_mapping_hash)
        {
            return Err(invalid("corner mapping digest mismatch"));
        }
        Ok(LoadedUvAttachment {
            manifest,
            corner_map,
            corner_mapping_hash,
            uvs,
        })
    };
    load().map_err(|e| PolykeelError::Diagnostic {
        code: DiagnosticCode::UvMappingAmbiguous,
        message: format!("{expected_part_id}: {e}"),
    })
}

pub fn export_bake_handoff(pairs: &[BakePairInput<'_>], out_dir: &Path) -> Result<BakeHandoff> {
    let first = pairs.first().ok_or_else(|| invalid("empty bake pairs"))?;
    let stage = Stage::new(out_dir)?;
    let mut ids = BTreeSet::new();
    let mut records = Vec::new();
    for (i, input) in pairs.iter().enumerate() {
        let BakePairInput {
            pair_id,
            high,
            low,
            cage,
        } = *input;
        if let Some(mesh) = cage
            && (mesh.positions.len() != low.mesh.positions.len()
                || mesh.indices != low.mesh.indices)
        {
            return Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::CageTopologyMismatch,
                message: format!(
                    "{pair_id}: cage must preserve Low vertex count and ordered indices"
                ),
            });
        }
        if !ids.insert(pair_id) || high.part_id != low.part_id || high.transform != low.transform {
            return Err(invalid(
                "duplicate pair or mismatched High/Low part or frame",
            ));
        }
        high.validate(&high.mesh)?;
        low.validate(&low.mesh)?;
        let high_name = format!("pair_{i}_high.obj");
        let low_name = format!("pair_{i}_low.obj");
        write_local(high, &high.mesh, &stage.dir.join(&high_name))?;
        write_local(low, &low.mesh, &stage.dir.join(&low_name))?;
        let cage = if let Some(mesh) = cage {
            mesh.validate()?;
            let name = format!("pair_{i}_cage.obj");
            write_local(low, mesh, &stage.dir.join(&name))?;
            Some(Cage {
                path: stage.relative(&name),
                source: CageSource::LowPoly,
                topology_hash: mesh.topology_hash(),
            })
        } else {
            None
        };
        let slots: BTreeSet<_> = low
            .slots(&low.mesh)?
            .into_iter()
            .chain(high.slots(&high.mesh)?)
            .collect();
        records.push(BakePair {
            part_id: low.part_id.clone(),
            pair_id: pair_id.into(),
            pivot: PivotSpec::Named(Pivot::Preserve),
            pivot_anchor: None,
            high_poly: HighPoly {
                path: stage.relative(&high_name),
                geometry_hash: high.geometry_hash,
                topology_hash: high.topology_hash,
            },
            low_poly: LowPoly {
                path: stage.relative(&low_name),
                geometry_hash: low.geometry_hash,
                topology_hash: low.topology_hash,
                uv_binding_status: low.uv_binding_status,
            },
            cage,
            id_mapping: slots
                .iter()
                .map(|slot| (slot.to_string(), MappedId::Name(slot.to_string())))
                .collect(),
            material_slots: slots.into_iter().collect(),
            extensions: BTreeMap::from([("transform".into(), json!(low.transform))]),
        });
    }
    let manifest = BakeHandoff {
        schema_version: 1,
        kind: BakeKind::BakeHandoff,
        asset_id: first.low.part_id.to_string(),
        coordinates: coordinates(),
        pairs: records,
        extensions: BTreeMap::from([("outputs".into(), json!(stage.outputs()?))]),
    };
    stage.commit(&manifest, &out_dir.join("bake_handoff.json"))?;
    Ok(manifest)
}
