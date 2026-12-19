use crate::*;
use glam::{DMat3, DMat4};
use polykeel_mesh::{Edge, edge_key};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, BinaryHeap},
};

#[derive(Debug)]
struct Candidate {
    edge: Edge,
    stamp: [usize; 2],
    cost: f64,
    position: DVec3,
}
impl Ord for Candidate {
    fn cmp(&self, rhs: &Self) -> Ordering {
        rhs.cost
            .total_cmp(&self.cost)
            .then_with(|| rhs.edge.cmp(&self.edge))
            .then_with(|| self.stamp.cmp(&rhs.stamp))
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}
impl PartialEq for Candidate {
    fn eq(&self, rhs: &Self) -> bool {
        self.cmp(rhs) == Ordering::Equal
    }
}
impl Eq for Candidate {}

#[derive(Default)]
struct Vertex {
    quadric: DMat4,
    faces: BTreeSet<usize>,
    locked: bool,
    generation: usize,
    bound: f64,
}
fn enqueue(
    heap: &mut BinaryHeap<Candidate>,
    v: &[Vertex],
    pos: &[DVec3],
    edge: Edge,
    max_error: f64,
) {
    let (a, b) = (edge.0 as usize, edge.1 as usize);
    if v[a].locked || v[b].locked {
        return;
    }
    let q = v[a].quadric + v[b].quadric;
    let (p, r) = (pos[a], pos[b]);
    let mid = (p + r) * 0.5;
    let linear = DMat3::from_mat4(q);
    let mut points = [p, r, mid, mid];
    if linear.determinant().abs() > 1e-12 {
        let x = linear.inverse() * -q.w_axis.truncate();
        if x.distance_squared(mid) <= p.distance_squared(r) {
            points[3] = x;
        }
    }
    let mut cost = f64::INFINITY;
    let mut position = mid;
    for x in points {
        // A conservative length bound for every original vertex represented
        // by the two clusters. Quadric costs are squared plane errors, not metres.
        if v[a].bound + x.distance(p) > max_error || v[b].bound + x.distance(r) > max_error {
            continue;
        }
        let h = x.extend(1.);
        let c = h.dot(q * h).max(0.);
        if c < cost {
            cost = c;
            position = x;
        }
    }
    if cost.is_finite() {
        heap.push(Candidate {
            edge,
            stamp: [v[a].generation, v[b].generation],
            cost,
            position,
        });
    }
}
fn fan(v: &Vertex, tris: &[[u32; 3]], id: u32) -> BTreeSet<u32> {
    v.faces
        .iter()
        .flat_map(|&i| tris[i])
        .filter(|&x| x != id)
        .collect()
}
fn allowed(c: &Candidate, v: &[Vertex], p: &[DVec3], tris: &[[u32; 3]]) -> bool {
    let (a, b) = c.edge;
    let (x, y) = (&v[a as usize], &v[b as usize]);
    if c.stamp != [x.generation, y.generation] || x.faces.is_empty() || y.faces.is_empty() {
        return false;
    }
    let shared = x.faces.intersection(&y.faces).count();
    if !(1..=2).contains(&shared)
        || fan(x, tris, a).intersection(&fan(y, tris, b)).count() != shared
    {
        return false;
    }
    let mut unique = BTreeSet::new();
    for &i in x.faces.union(&y.faces) {
        let t = tris[i];
        if t.contains(&a) && t.contains(&b) {
            continue;
        }
        let mut sorted = t.map(|k| if k == b { a } else { k });
        sorted.sort_unstable();
        if !unique.insert(sorted) {
            return false;
        }
        let [l, m, n] = t.map(|k| p[k as usize]);
        let [u, w, z] = t.map(|k| {
            if k == a || k == b {
                c.position
            } else {
                p[k as usize]
            }
        });
        let after = (w - u).cross(z - u);
        if after.dot((m - l).cross(n - l)) <= 0.
            || after.length() <= 1e-6 * u.distance(w).max(w.distance(z)).max(z.distance(u))
        {
            return false;
        }
    }
    true
}
/// The returned count can exceed target_tris when all remaining edges are
/// protected or over budget. Use qem_decimate_poly for explicit control creases.
pub fn qem_decimate(
    m: &TriMesh,
    target_tris: usize,
    max_error: f64,
    preserve_boundary: bool,
    preserve_materials: bool,
) -> Result<TriMesh> {
    decimate(
        m,
        target_tris,
        max_error,
        preserve_boundary,
        preserve_materials,
        &BTreeSet::new(),
    )
}
pub fn qem_decimate_poly(
    m: &PolyMesh,
    target_tris: usize,
    max_error: f64,
    preserve_boundary: bool,
    preserve_materials: bool,
) -> Result<TriMesh> {
    let mut locked = BTreeSet::new();
    for (&(a, b), &s) in &m.edge_creases {
        if s > 0. {
            locked.extend([a, b]);
        }
    }
    for &(a, b) in m.hard_edges.iter().chain(&m.uv_seams) {
        locked.extend([a, b]);
    }
    decimate(
        &m.to_trimesh()?,
        target_tris,
        max_error,
        preserve_boundary,
        preserve_materials,
        &locked,
    )
}
fn decimate(
    m: &TriMesh,
    target: usize,
    max_error: f64,
    boundary: bool,
    material: bool,
    locked: &BTreeSet<u32>,
) -> Result<TriMesh> {
    m.validate()?;
    if max_error.is_nan() || max_error < 0. || target == 0 {
        return Err(Invalid("invalid LOD budget"));
    }
    if target >= m.indices.len() {
        return Ok(m.clone());
    }
    let mut pos = m.positions.clone();
    let mut tris = m.indices.clone();
    let mut vertices: Vec<_> = (0..pos.len())
        .map(|i| Vertex {
            quadric: DMat4::ZERO,
            locked: locked.contains(&(i as u32)),
            ..Default::default()
        })
        .collect();
    let mut edges = BTreeMap::<Edge, Vec<usize>>::new();
    for (fi, &tri) in tris.iter().enumerate() {
        let [a, b, c] = tri.map(|i| pos[i as usize]);
        let n = unit((b - a).cross(c - a))?;
        let plane = n.extend(-n.dot(a));
        let q = DMat4::from_cols(
            plane * plane.x,
            plane * plane.y,
            plane * plane.z,
            plane * plane.w,
        );
        for j in 0..3 {
            let id = tri[j];
            let v = &mut vertices[id as usize];
            v.quadric += q;
            v.faces.insert(fi);
            edges
                .entry(edge_key(id, tri[(j + 1) % 3]))
                .or_default()
                .push(fi);
        }
    }
    for (&(a, b), faces) in &edges {
        let mut protect = faces.len() > 2 || (boundary && faces.len() == 1);
        if let [i, j] = faces[..] {
            protect |= material && m.face_materials.get(i) != m.face_materials.get(j);
            for uv in m.corner_uvs.values() {
                for k in [a, b] {
                    let at = |face: usize| {
                        uv[3 * face + tris[face].iter().position(|&id| id == k).unwrap()]
                    };
                    protect |= at(i) != at(j);
                }
            }
        }
        if protect {
            vertices[a as usize].locked = true;
            vertices[b as usize].locked = true;
        }
    }
    let mut heap = BinaryHeap::new();
    for edge in edges.into_keys() {
        enqueue(&mut heap, &vertices, &pos, edge, max_error);
    }
    let mut remaining = tris.len();
    let mut removed = vec![false; remaining];
    while remaining > target {
        let Some(c) = heap.pop() else {
            break;
        };
        if !allowed(&c, &vertices, &pos, &tris) {
            continue;
        }
        let (a, b) = c.edge;
        let (x, y) = (a as usize, b as usize);
        let mut touched = BTreeSet::from([a, b]);
        let changed: Vec<_> = vertices[x]
            .faces
            .union(&vertices[y].faces)
            .copied()
            .collect();
        for i in changed {
            let tri = tris[i];
            touched.extend(tri);
            if tri.contains(&a) && tri.contains(&b) {
                for k in tri {
                    vertices[k as usize].faces.remove(&i);
                }
                removed[i] = true;
                remaining -= 1;
            } else {
                tris[i] = tri.map(|k| if k == b { a } else { k });
                vertices[x].faces.insert(i);
            }
        }
        vertices[y].faces.clear();
        vertices[x].bound = (vertices[x].bound + pos[x].distance(c.position))
            .max(vertices[y].bound + pos[y].distance(c.position));
        pos[x] = c.position;
        vertices[x].quadric = vertices[x].quadric + vertices[y].quadric;
        let mut dirty = BTreeSet::new();
        for i in touched {
            let v = &mut vertices[i as usize];
            v.generation += 1;
            for j in fan(v, &tris, i) {
                dirty.insert(edge_key(i, j));
            }
        }
        for edge in dirty {
            enqueue(&mut heap, &vertices, &pos, edge, max_error);
        }
    }
    let keep: Vec<_> = tris
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !removed[*i])
        .collect();
    let mut out = crate::modifiers_hard::compact_triangles(m, &pos, &keep)?;
    if remaining == m.indices.len() {
        return Ok(m.clone());
    }
    // Connectivity changed. The previous polygon-corner and diagonal flags
    // no longer describe these triangles.
    out.sources.clear();
    out.is_original_edge.clear();
    out.corner_normals.clear();
    let stats = out.check_manifold_stats()?;
    if stats.non_manifold_edges
        + stats.non_manifold_vertices
        + stats.inconsistent_winding
        + stats.degenerate_faces
        != 0
    {
        return Err(error(Code::LodDeviation, "invalid collapse topology"));
    }
    Ok(out)
}
