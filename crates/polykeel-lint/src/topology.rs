use polykeel_core::{DiagnosticCode, PolykeelError, Tolerance};
use polykeel_mesh::{ManifoldStats, TriMesh, edge_key};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct TopologyReport {
    pub codes: Vec<DiagnosticCode>,
    pub invalid: Option<PolykeelError>,
    pub stats: ManifoldStats,
    pub components: usize,
    pub degenerate_faces: Vec<usize>,
}

pub fn check_topology(mesh: &TriMesh) -> TopologyReport {
    check_topology_with(mesh, false, false)
}

/// Uses geometric edges. Corner UV and normal splits do not change connectivity.
pub fn check_topology_with(
    mesh: &TriMesh,
    allow_boundary: bool,
    allow_multiple_shells: bool,
) -> TopologyReport {
    let mut report = TopologyReport::default();
    let stats = mesh.validate().and_then(|_| {
        if mesh.indices.is_empty() {
            return Err(PolykeelError::InvalidGeometry("empty required mesh"));
        }
        mesh.check_manifold_stats()
    });
    report.stats = match stats {
        Ok(stats) => stats,
        Err(error) => {
            report.codes.push(DiagnosticCode::InvalidGeometry);
            report.invalid = Some(error);
            return report;
        }
    };
    let stats = report.stats;
    if stats.degenerate_faces > 0 {
        report.codes.push(DiagnosticCode::DegenerateFace);
        let eps = Tolerance::default().at(mesh.compute_aabb().unwrap().diagonal());
        for (i, tri) in mesh.indices.iter().enumerate() {
            let [a, b, c] = tri.map(|v| mesh.positions[v as usize]);
            if (b - a).cross(c - a).length()
                <= a.distance(b).max(b.distance(c)).max(c.distance(a)) * eps
            {
                report.degenerate_faces.push(i);
            }
        }
    }
    if (!allow_boundary && stats.boundary_edges > 0)
        || stats.non_manifold_edges + stats.non_manifold_vertices + stats.inconsistent_winding > 0
    {
        report.codes.push(DiagnosticCode::NonManifold);
    }

    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut edges = HashMap::new();
    let mut parent: Vec<_> = (0..mesh.indices.len()).collect();
    report.components = parent.len();
    for (i, tri) in mesh.indices.iter().enumerate() {
        for j in 0..3 {
            let key = edge_key(tri[j], tri[(j + 1) % 3]);
            if let Some(&other) = edges.get(&key) {
                let a = root(&mut parent, i);
                let b = root(&mut parent, other);
                if a != b {
                    parent[a] = b;
                    report.components -= 1;
                }
            } else {
                edges.insert(key, i);
            }
        }
    }
    if report.components > 1 && !allow_multiple_shells {
        report.codes.push(DiagnosticCode::Disconnected);
    }
    report
}
