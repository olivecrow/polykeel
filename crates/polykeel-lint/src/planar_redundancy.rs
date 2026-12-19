//! Lower bounds for triangulating planar regions without crossing authored cuts.
use crate::Result;
use polykeel_core::{Aabb3, FaceGroupId, MaterialSlotId, PolykeelError};
use polykeel_mesh::{Edge, PolyMesh, ProvenanceTable, TriMesh, edge_key};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct PlanarRegion {
    /// Sorted source polygon indices, or triangle indices for an unmapped mesh.
    pub face_indices: Vec<u32>,
    pub triangles: usize,
    pub min_triangles: usize,
    pub boundary_vertices: usize,
    pub holes: usize,
    pub ratio: f64,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct PlanarRedundancyReport {
    pub total_triangles: usize,
    pub redundant_triangles: usize,
    pub redundancy_ratio: f64,
    pub regions: Vec<PlanarRegion>,
}

fn face_labels<'a>(
    poly: &'a PolyMesh,
    tri: &'a TriMesh,
    provenance: &ProvenanceTable,
    i: usize,
) -> (Option<&'a MaterialSlotId>, Option<&'a FaceGroupId>) {
    let source = tri.sources.get(i).map_or(i, |s| s.face as usize);
    let face = poly.faces.get(source);
    let material = tri
        .face_materials
        .get(i)
        .or_else(|| face.map(|f| &f.material_slot));
    let group = tri
        .face_groups
        .get(i)
        .or_else(|| face.map(|f| &f.face_group))
        .and_then(Option::as_ref);
    let authored = group.filter(|g| {
        let numbered = g
            .as_str()
            .strip_prefix("face.")
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()));
        let record = tri
            .face_provenance
            .get(i)
            .or_else(|| face.map(|f| &f.provenance))
            .and_then(|&id| provenance.get(id));
        !(numbered && record.is_none_or(|r| r.operation == "poly_build"))
    });
    (material, authored)
}

// Directed half-edges use the same offsets as triangle corner streams.
fn next(h: usize) -> usize {
    h / 3 * 3 + (h + 1) % 3
}

fn continuous(tri: &TriMesh, a: usize, b: usize) -> bool {
    tri.corner_colors.get(a) == tri.corner_colors.get(b)
        && (tri.corner_normals.is_empty()
            || tri.corner_normals[a].abs_diff_eq(tri.corner_normals[b], 1e-12))
        && tri.corner_uvs.values().all(|uv| uv[a] == uv[b])
}

enum Incidence {
    One(usize),
    Two(usize, usize),
    Many,
}

fn adjacency(
    poly: &PolyMesh,
    tri: &TriMesh,
    provenance: &ProvenanceTable,
    protected: &mut [bool],
) -> Vec<Option<usize>> {
    let vertices = tri.indices.as_flattened();
    let mut edges = HashMap::<Edge, Incidence>::new();
    for (h, &v) in vertices.iter().enumerate() {
        edges
            .entry(edge_key(v, vertices[next(h)]))
            .and_modify(|e| {
                *e = match *e {
                    Incidence::One(a) => Incidence::Two(a, h),
                    _ => Incidence::Many,
                }
            })
            .or_insert(Incidence::One(h));
    }
    let mut twins = vec![None; vertices.len()];
    for (edge @ (u, v), incident) in edges {
        let marked = poly.uv_seams.contains(&edge)
            || poly.hard_edges.contains(&edge)
            || poly.edge_creases.get(&edge).is_some_and(|&w| w > 0.);
        if !marked {
            match incident {
                // A straight open outline can lose intermediate vertices.
                Incidence::One(_) => continue,
                Incidence::Two(a, b)
                    if vertices[a] != vertices[b]
                        && face_labels(poly, tri, provenance, a / 3)
                            == face_labels(poly, tri, provenance, b / 3)
                        && continuous(tri, a, next(b))
                        && continuous(tri, next(a), b) =>
                {
                    twins[a] = Some(b);
                    twins[b] = Some(a);
                    continue;
                }
                _ => {}
            }
        }
        protected[u as usize] = true;
        protected[v as usize] = true;
    }
    twins
}

fn partition(
    tri: &TriMesh,
    twins: &[Option<usize>],
    cos_limit: f64,
) -> Result<(Vec<usize>, Vec<usize>)> {
    let points = |i: usize| tri.indices[i].map(|v| tri.positions[v as usize]);
    let normals = (0..tri.indices.len())
        .map(|i| {
            let [a, b, c] = points(i);
            (b - a)
                .cross(c - a)
                .try_normalize()
                .ok_or(PolykeelError::InvalidGeometry(
                    "degenerate triangle in planar region",
                ))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut label = vec![usize::MAX; normals.len()];
    // One contiguous BFS queue also stores each finished region in traversal order.
    let mut order = Vec::with_capacity(normals.len());
    let mut deferred = BinaryHeap::new();
    for seed in 0..normals.len() {
        if label[seed] != usize::MAX {
            continue;
        }
        let normal = normals[seed];
        let origin = points(seed)[0];
        let mut bounds = Aabb3::from_points(&points(seed)).unwrap();
        let mut cursor = order.len();
        label[seed] = seed;
        order.push(seed);
        deferred.clear();
        while cursor < order.len() {
            let i = order[cursor];
            cursor += 1;
            for &twin in twins[3 * i..3 * i + 3].iter().flatten() {
                let j = twin / 3;
                if label[j] != usize::MAX || normal.dot(normals[j]) < cos_limit {
                    continue;
                }
                let candidate = points(j);
                let enlarged = bounds.union(Aabb3::from_points(&candidate).unwrap());
                let tolerance = 1e-6_f64.max(enlarged.diagonal() * 1e-7);
                let distance = candidate
                    .into_iter()
                    .map(|p| (p - origin).dot(normal).abs())
                    .fold(0., f64::max);
                if distance <= tolerance {
                    bounds = enlarged;
                    label[j] = seed;
                    order.push(j);
                } else {
                    // Positive distances have the same order as their IEEE bits.
                    deferred.push(Reverse((distance.to_bits(), j)));
                }
            }
            // A newly reached part of the plane can increase the distance budget.
            while let Some(&Reverse((bits, j))) = deferred.peek()
                && f64::from_bits(bits) <= bounds.diagonal() * 1e-7
            {
                deferred.pop();
                if label[j] == usize::MAX {
                    bounds = bounds.union(Aabb3::from_points(&points(j)).unwrap());
                    label[j] = seed;
                    order.push(j);
                }
            }
        }
    }
    Ok((order, label))
}

pub fn planar_redundancy(
    poly: &PolyMesh,
    tri: &TriMesh,
    provenance: &ProvenanceTable,
) -> Result<PlanarRedundancyReport> {
    tri.validate()?;
    let total_triangles = tri.indices.len();
    if total_triangles > u32::MAX as usize {
        return Err(PolykeelError::InvalidGeometry("triangle index exceeds u32"));
    }
    let mut report = PlanarRedundancyReport {
        total_triangles,
        ..Default::default()
    };
    let cos_limit = 0.1_f64.to_radians().cos();
    let mut protected = vec![false; tri.positions.len()];
    let mut twins = adjacency(poly, tri, provenance, &mut protected);
    let (order, label) = partition(tri, &twins, cos_limit)?;
    let vertices = tri.indices.as_flattened();
    let mut degree = vec![0u8; tri.positions.len()];
    // Cut both directed links at a fold but count the geometric edge only once.
    for (h, twin) in twins.iter_mut().enumerate() {
        if let Some(t) = *twin {
            if label[h / 3] == label[t / 3] {
                continue;
            }
            *twin = None;
            if t < h {
                continue;
            }
        }
        for v in [vertices[h], vertices[next(h)]] {
            let d = &mut degree[v as usize];
            *d = d.saturating_add(1);
        }
    }
    let mut visited = vec![false; twins.len()];
    let point = |h: usize| tri.positions[vertices[h] as usize];
    for region in order.chunk_by(|&a, &b| label[a] == label[b]) {
        let triangles = region.len();
        if triangles < 2 {
            continue;
        }
        let mut loops = 0usize;
        let mut boundary_vertices = 0;
        for start in region.iter().flat_map(|&i| 3 * i..3 * i + 3) {
            if twins[start].is_some() || visited[start] {
                continue;
            }
            loops += 1;
            let mut h = start;
            loop {
                visited[h] = true;
                // Rotate around the endpoint through its own fan. This also
                // separates loops meeting at a junction or a protected slit.
                let mut out = next(h);
                while let Some(twin) = twins[out] {
                    out = next(twin);
                }
                let v = vertices[out] as usize;
                let incoming = (point(out) - point(h)).normalize();
                let outgoing = (point(next(out)) - point(out)).normalize();
                if protected[v] || degree[v] >= 3 || incoming.dot(outgoing) < cos_limit {
                    boundary_vertices += 1;
                }
                h = out;
                if h == start {
                    break;
                }
            }
        }
        let holes = loops.saturating_sub(1);
        let min_triangles = (boundary_vertices + 2 * holes).saturating_sub(2).max(1);
        let redundant = triangles.saturating_sub(min_triangles);
        if redundant > 0 {
            let mut face_indices: Vec<_> = region
                .iter()
                .map(|&i| tri.sources.get(i).map_or(i as u32, |s| s.face))
                .collect();
            face_indices.sort_unstable();
            face_indices.dedup();
            report.redundant_triangles += redundant;
            report.regions.push(PlanarRegion {
                face_indices,
                triangles,
                min_triangles,
                boundary_vertices,
                holes,
                ratio: redundant as f64 / triangles as f64,
            });
        }
    }
    if total_triangles > 0 {
        report.redundancy_ratio = report.redundant_triangles as f64 / total_triangles as f64;
    }
    Ok(report)
}
