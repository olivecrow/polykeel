use crate::Result;
use polykeel_core::{DVec3, DiagnosticCode, PolykeelError::InvalidGeometry};
use polykeel_mesh::TriMesh;
use polykeel_spatial::{ClosestPair, MeshBlas};

#[derive(Debug)]
pub struct LodDeviation {
    pub code: Option<DiagnosticCode>,
    pub max_distance: f64,
    pub directed_distances: [f64; 2],
    pub witness: ClosestPair,
    pub samples: usize,
}

/// Sample vertices, edge midpoints and face centers. Distances are to triangles,
/// so a different tessellation of the same plane does not count as displacement.
pub fn check_lod_deviation(source: &TriMesh, lod: &TriMesh, limit: f64) -> Result<LodDeviation> {
    if !limit.is_finite() || limit < 0. || source.indices.is_empty() || lod.indices.is_empty() {
        return Err(InvalidGeometry("invalid LOD input"));
    }
    let a = MeshBlas::build(source)?;
    let b = MeshBlas::build(lod)?;
    let mut distances = [0.0_f64; 2];
    let mut witness = ClosestPair {
        first: DVec3::ZERO,
        second: DVec3::ZERO,
    };
    let mut max_distance = -1.;
    for (k, (mesh, target)) in [(source, &b), (lod, &a)].into_iter().enumerate() {
        for face in &mesh.indices {
            let [u, v, w] = face.map(|id| mesh.positions[id as usize]);
            for p in [
                u,
                v,
                w,
                (u + v) * 0.5,
                (v + w) * 0.5,
                (w + u) * 0.5,
                (u + v + w) / 3.,
            ] {
                let q = target
                    .closest_point(p)
                    .ok_or(InvalidGeometry("missing LOD surface"))?;
                let d = p.distance(q);
                distances[k] = distances[k].max(d);
                if d > max_distance {
                    max_distance = d;
                    witness = if k == 0 {
                        ClosestPair {
                            first: p,
                            second: q,
                        }
                    } else {
                        ClosestPair {
                            first: q,
                            second: p,
                        }
                    };
                }
            }
        }
    }
    Ok(LodDeviation {
        code: (max_distance > limit).then_some(DiagnosticCode::LodDeviation),
        max_distance,
        directed_distances: distances,
        witness,
        samples: 7 * (source.indices.len() + lod.indices.len()),
    })
}
