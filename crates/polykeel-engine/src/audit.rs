//! Read-only GLB audit. Keep file costs independent of evaluated scene counts.
use super::*;
use io::inventory::read_export_glb;
use polykeel_lint::check_topology_with;
use std::cmp::Reverse;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub require_uv: BTreeSet<String>,
    pub allow_open: BTreeSet<String>,
    pub budgets: BTreeMap<String, u64>,
}

#[derive(Default, Serialize)]
pub struct Costs {
    pub placements: usize,
    pub stored_meshes: usize,
    pub unique_meshes: usize,
    pub unique_triangles: usize,
    pub placed_triangles: usize,
    pub placed_vertices: usize,
    pub stored_triangles: usize,
    pub stored_vertices: usize,
    pub geometry_bytes: usize,
    pub file_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_vertices: Option<usize>,
}

#[derive(Serialize)]
pub struct PartCost {
    pub id: String,
    pub mesh: usize,
    pub triangles: usize,
    pub split_vertices: usize,
    pub boundary_edges: usize,
}

#[derive(Serialize)]
pub struct MeshCost {
    pub mesh: usize,
    pub triangles: usize,
    pub split_vertices: usize,
    pub placements: usize,
    pub placed_triangles: usize,
    pub example_part: Option<String>,
}

#[derive(Serialize, Default)]
pub struct Finding {
    pub code: String,
    pub count: usize,
    pub parts: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

#[derive(Serialize)]
pub struct Audit {
    pub cost: Costs,
    pub parts: Vec<PartCost>,
    pub meshes: Vec<MeshCost>,
    pub findings: Vec<Finding>,
}

#[derive(Default)]
struct Findings(BTreeMap<(String, Option<String>), Finding>);

impl Findings {
    fn record(
        &mut self,
        code: &str,
        field: Option<&str>,
        count: usize,
        part: &str,
    ) -> &mut Finding {
        let key = (code.to_owned(), field.map(str::to_owned));
        let item = self
            .0
            .entry(key)
            .or_insert_with_key(|(code, field)| Finding {
                code: code.clone(),
                field: field.clone(),
                ..Default::default()
            });
        item.count += count;
        item.parts.insert(part.to_owned());
        item
    }
}

/// IDs in the artifact use the same qualification as compile (instance.part).
/// Comparing IDs and triangle counts can detect stale exports. It is not a
/// byte-for-byte proof that the paired scene produced the artifact.
pub fn check_glb(path: &Path, options: &Options, scene: Option<&WorldAssembly>) -> Result<Audit> {
    let glb = read_export_glb(path)?;
    let mut findings = Findings::default();
    let mut cost = Costs {
        placements: glb.placements.len(),
        stored_meshes: glb.meshes.len(),
        stored_triangles: glb.stored_triangles,
        stored_vertices: glb.stored_vertices,
        geometry_bytes: glb.geometry_bytes,
        file_bytes: glb.file_bytes,
        ..Costs::default()
    };
    let mut parts = Vec::with_capacity(cost.placements);
    let mut groups = vec![Vec::new(); cost.stored_meshes];
    for (id, placement) in &glb.placements {
        groups[placement.mesh].push(id.as_str());
        if !placement.valid_transform {
            findings.record("INVALID_TRANSFORM", None, 1, id);
        }
    }
    let mut meshes = Vec::with_capacity(cost.stored_meshes);
    for (index, (mesh, ids)) in glb.meshes.iter().zip(groups).enumerate() {
        let placements = ids.len();
        let placed_triangles = mesh.triangles * placements;
        if placements != 0 {
            cost.unique_meshes += 1;
            cost.unique_triangles += mesh.triangles;
        }
        cost.placed_triangles += placed_triangles;
        cost.placed_vertices += mesh.split_vertices * placements;
        meshes.push(MeshCost {
            mesh: index,
            triangles: mesh.triangles,
            split_vertices: mesh.split_vertices,
            placements,
            placed_triangles,
            example_part: ids.first().map(|s| s.to_string()),
        });

        // Check each shared stream once. Boundary intent is per placement.
        let report = check_topology_with(&mesh.topology, true, true);
        let boundary_edges = report.stats.boundary_edges;
        let mut issues = mesh.issues.clone();
        if report.invalid.is_some() && issues.is_empty() {
            issues.insert("INVALID_GEOMETRY", 1);
        }
        if report.stats.degenerate_faces > 0 {
            issues.insert("DEGENERATE_FACE", report.stats.degenerate_faces);
        }
        let non_manifold = report.stats.non_manifold_edges
            + report.stats.non_manifold_vertices
            + report.stats.inconsistent_winding;
        if non_manifold != 0 {
            issues.insert("NON_MANIFOLD", non_manifold);
        }
        if ids.is_empty() {
            for (code, count) in &issues {
                findings.record(code, None, *count, &format!("mesh[{index}]"));
            }
        }
        for id in ids {
            for (code, count) in &issues {
                findings.record(code, None, *count, id);
            }
            if boundary_edges > 0 && !options.allow_open.contains(id) {
                findings.record("OPEN_BOUNDARY", None, boundary_edges, id);
            }
            for channel in options.require_uv.difference(&mesh.uv_channels) {
                findings.record("MISSING_UV", Some(channel), 1, id);
            }
            parts.push(PartCost {
                id: id.to_owned(),
                mesh: index,
                triangles: mesh.triangles,
                split_vertices: mesh.split_vertices,
                boundary_edges,
            });
        }
    }
    if let Some(world) = scene {
        let mut remaining: BTreeSet<_> = glb.placements.keys().collect();
        let mut vertices = 0;
        for part in world.parts.values() {
            let id = qualified(&part.placed.key).replace('/', ".");
            vertices += part.mesh.positions.len();
            if !remaining.remove(&id)
                || glb.meshes[glb.placements[&id].mesh].triangles != part.mesh.indices.len()
            {
                findings.record("SCENE_PART_MISMATCH", None, 1, &id);
            }
        }
        for id in remaining {
            findings.record("SCENE_PART_MISMATCH", None, 1, id);
        }
        cost.scene_vertices = Some(vertices);
    }
    parts.sort_by(|a, b| b.triangles.cmp(&a.triangles).then(a.id.cmp(&b.id)));
    meshes.sort_by_key(|m| (Reverse(m.placed_triangles), m.mesh));
    for (metric, &limit) in &options.budgets {
        let actual = match metric.as_str() {
            "part_triangles" => parts[0].triangles,
            "unique_triangles" => cost.unique_triangles,
            "placed_triangles" => cost.placed_triangles,
            "stored_triangles" => cost.stored_triangles,
            "stored_vertices" => cost.stored_vertices,
            "placed_vertices" => cost.placed_vertices,
            "geometry_bytes" => cost.geometry_bytes,
            "file_bytes" => cost.file_bytes,
            _ => return Err(invalid(format!("unknown budget metric {metric}"))),
        };
        if actual as u64 > limit {
            let per_part = metric == "part_triangles";
            let mut matching = parts
                .iter()
                .take_while(|p| !per_part || p.triangles as u64 > limit);
            let f = findings.record(
                "BUDGET_EXCEEDED",
                Some(metric),
                1,
                &matching.next().unwrap().id,
            );
            f.actual = Some(actual);
            f.limit = Some(limit);
            f.parts.extend(matching.map(|p| p.id.clone()));
            if per_part {
                f.count = f.parts.len();
            }
        }
    }
    Ok(Audit {
        cost,
        parts,
        meshes,
        findings: findings.0.into_values().collect(),
    })
}
