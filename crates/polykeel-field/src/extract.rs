use crate::{Result, SdfNode};
use glam::{DMat3, DVec3};
use polykeel_core::{Aabb3, DiagnosticCode, PolykeelError};
use polykeel_mesh::TriMesh;
use rayon::prelude::*;

pub fn extract_surface_nets(
    field: &SdfNode,
    bounds: Aabb3,
    voxel_size: f64,
    max_cells: usize,
) -> Result<TriMesh> {
    extract(field, bounds, voxel_size, max_cells, false)
}
pub fn extract_dual_contouring(
    field: &SdfNode,
    bounds: Aabb3,
    voxel_size: f64,
    max_cells: usize,
) -> Result<TriMesh> {
    extract(field, bounds, voxel_size, max_cells, true)
}

// With positive regularization, every free subsystem has a unique minimum.
// If the unconstrained solution is outside, test each face, edge and corner.
fn bounded_qef(a: DMat3, b: DVec3, mean: DVec3) -> DVec3 {
    let a = a + DMat3::IDENTITY * 1e-6;
    let b = b + mean * 1e-6;
    let mut best = mean;
    let cost = |x: DVec3| x.dot(a * x - 2. * b);
    for mut code in 0..27 {
        let mut free = DVec3::ONE;
        let mut fixed = DVec3::ZERO;
        for i in 0..3 {
            match code % 3 {
                1 => free[i] = 0.,
                2 => {
                    free[i] = 0.;
                    fixed[i] = 1.;
                }
                _ => (),
            }
            code /= 3;
        }
        let m = DMat3::from_diagonal(free);
        let x = (m * a * m + (DMat3::IDENTITY - m)).inverse() * (free * (b - a * fixed)) + fixed;
        if x.min_element() >= 0. && x.max_element() <= 1. {
            if free == DVec3::ONE {
                return x;
            }
            if cost(x) < cost(best) {
                best = x;
            }
        }
    }
    best
}
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];
fn corner(i: usize) -> DVec3 {
    DVec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, (i >> 2) as f64)
}
fn cell_vertex(field: &SdfNode, p: DVec3, h: f64, v: [f64; 8], dual: bool) -> DVec3 {
    let mut sum = DVec3::ZERO;
    let mut count = 0.;
    let mut a = DMat3::ZERO;
    let mut b = DVec3::ZERO;
    for (i, j) in EDGES {
        if (v[i] < 0.) == (v[j] < 0.) {
            continue;
        }
        let (u, w) = (corner(i), corner(j));
        let mut x = u.lerp(w, v[i] / (v[i] - v[j]));
        if dual {
            // Refine the zero using a bracket, including exact endpoint hits.
            let (mut lo, mut hi) = (u, w);
            for _ in 0..10 {
                let f = field.eval(p + h * x);
                if f.abs() <= h * 1e-10 {
                    break;
                }
                if (f < 0.) == (v[i] < 0.) {
                    lo = x;
                } else {
                    hi = x;
                }
                x = (lo + hi) * 0.5;
            }
            let n = field.derivative(p + h * x, h * 1e-4).normalize_or_zero();
            a += DMat3::from_cols(n * n.x, n * n.y, n * n.z);
            b += n * n.dot(x);
        }
        sum += x;
        count += 1.;
    }
    let mean = sum / count;
    p + h * if dual { bounded_qef(a, b, mean) } else { mean }
}

fn extract(
    field: &SdfNode,
    bounds: Aabb3,
    h: f64,
    max_cells: usize,
    dual: bool,
) -> Result<TriMesh> {
    let size = bounds.size();
    if !size.is_finite() || size.min_element() <= 0. || !h.is_finite() || h <= 0. {
        return Err(PolykeelError::InvalidGeometry(
            "invalid field extent or voxel size",
        ));
    }
    let n = (size / h).ceil().to_array().map(|x| (x as usize).max(1));
    let budget = || PolykeelError::Diagnostic {
        code: DiagnosticCode::ResourceBudgetExceeded,
        message: format!(
            "grid {n:?}, limit {max_cells} cells or 2 GiB working memory; increase voxel_size"
        ),
    };
    let cells = n
        .into_iter()
        .try_fold(1usize, usize::checked_mul)
        .ok_or_else(budget)?;
    if cells > max_cells || cells >= u32::MAX as usize {
        return Err(budget());
    }
    let [nx, ny, nz] = n;
    let samples = (nx + 1)
        .checked_mul(ny + 1)
        .and_then(|v| v.checked_mul(nz + 1))
        .ok_or_else(budget)?;
    const LIMIT: usize = 2 << 30;
    if samples > LIMIT / 8 || cells > (LIMIT - samples * 8) / 8 {
        return Err(budget());
    }
    field.validate()?;
    let sx = nx + 1;
    let plane = sx * (ny + 1);
    let values: Vec<f64> = (0..samples)
        .into_par_iter()
        .map(|i| {
            let p = DVec3::new(
                (i % sx) as f64,
                (i / sx % (ny + 1)) as f64,
                (i / plane) as f64,
            );
            field.eval(bounds.min + p * h)
        })
        .collect();
    if values.par_iter().any(|v| !v.is_finite()) {
        return Err(PolykeelError::NonFinite);
    }
    let at = |i: usize| {
        let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
        let k = x + sx * y + plane * z;
        let v = [
            0,
            1,
            sx,
            sx + 1,
            plane,
            plane + 1,
            plane + sx,
            plane + sx + 1,
        ]
        .map(|d| values[k + d]);
        (DVec3::new(x as f64, y as f64, z as f64), v)
    };
    // A dense cell-to-vertex map fixes ordering independently of Rayon scheduling.
    let mut ids = vec![u32::MAX; cells];
    ids.par_iter_mut().enumerate().for_each(|(i, id)| {
        let (_, v) = at(i);
        if v[1..].iter().any(|&d| (d < 0.) != (v[0] < 0.)) {
            *id = 0;
        }
    });
    let active = ids.iter().filter(|&&i| i == 0).count();
    // Per active cell: at most three quads and eighteen corner normals.
    if active > (LIMIT - samples * 8 - cells * 4) / 640 {
        return Err(budget());
    }
    let mut indices = Vec::with_capacity(active);
    for (i, id) in ids.iter_mut().enumerate() {
        if *id == 0 {
            *id = indices.len() as u32;
            indices.push(i);
        }
    }
    let positions: Vec<_> = indices
        .par_iter()
        .map(|&i| {
            let (p, v) = at(i);
            cell_vertex(field, bounds.min + h * p, h, v, dual)
        })
        .collect();
    let normals: Vec<_> = positions
        .par_iter()
        .map(|&p| field.derivative(p, h * 1e-4).normalize_or_zero())
        .collect();
    let mut mesh = TriMesh {
        positions,
        indices: Vec::with_capacity(active * 2),
        ..Default::default()
    };
    let strides = [1, nx, nx * ny];
    for i in indices {
        let (coord, v) = at(i);
        for axis in 0..3 {
            let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
            if (v[0] < 0.) == (v[1 << axis] < 0.) || coord[u] == 0. || coord[w] == 0. {
                continue;
            }
            let (j, k) = (strides[u], strides[w]);
            let mut q = [ids[i], ids[i - j], ids[i - j - k], ids[i - k]];
            if v[0] >= 0. {
                q.swap(1, 3);
            }
            let [a, b, c, d] = q.map(|x| mesh.positions[x as usize]);
            if a.distance_squared(c) > b.distance_squared(d) {
                q.rotate_left(1);
            }
            let [a, b, c, d] = q;
            mesh.indices.extend([[a, b, c], [a, c, d]]);
        }
    }
    mesh.corner_normals.reserve_exact(mesh.indices.len() * 3);
    for &tri in &mesh.indices {
        let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
        let flat = (b - a).cross(c - a).normalize_or_zero();
        mesh.corner_normals.extend(tri.map(|i| {
            let n = normals[i as usize];
            if n == DVec3::ZERO { flat } else { n }
        }));
    }
    mesh.validate()?;
    Ok(mesh)
}
