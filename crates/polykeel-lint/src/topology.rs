use polykeel_core::{DiagnosticCode, PolykeelError};
use polykeel_mesh::{ManifoldDefect, ManifoldDetail, ManifoldStats, TriMesh};

#[derive(Debug, Default)]
pub struct TopologyReport {
    pub codes: Vec<DiagnosticCode>,
    pub invalid: Option<PolykeelError>,
    pub stats: ManifoldStats,
    pub components: usize,
    pub degenerate_faces: Vec<usize>,
    pub detail: ManifoldDetail,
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
        mesh.analyze_manifold()
    });
    (report.stats, report.detail) = match stats {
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
        report.degenerate_faces = report
            .detail
            .defects
            .iter()
            .filter_map(|&(i, d)| (d == ManifoldDefect::Degenerate).then_some(i))
            .collect();
    }
    if (!allow_boundary && stats.boundary_edges > 0)
        || stats.non_manifold_edges + stats.non_manifold_vertices + stats.inconsistent_winding > 0
    {
        report.codes.push(DiagnosticCode::NonManifold);
    }

    report.components = report.detail.components;
    if report.components > 1 && !allow_multiple_shells {
        report.codes.push(DiagnosticCode::Disconnected);
    }
    report
}
