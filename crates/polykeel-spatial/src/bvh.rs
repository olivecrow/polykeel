use crate::{
    AssemblyKey, ClosestPair, PlacedPart, Result, Triangle, closest_on_triangle, ray_triangle,
    segment_triangle, triangle_crossing, triangle_distance, triangle_normal,
};
use polykeel_core::{Aabb3, DMat4, DVec3, PolykeelError::InvalidGeometry};
use polykeel_mesh::TriMesh;
use std::{collections::BTreeSet, sync::Arc};

pub fn overlaps(a: Aabb3, b: Aabb3) -> bool {
    a.min.cmple(b.max).all() && b.min.cmple(a.max).all()
}

pub fn expanded(b: Aabb3, padding: f64) -> Aabb3 {
    let p = DVec3::splat(padding);
    Aabb3 {
        min: b.min - p,
        max: b.max + p,
    }
}
pub fn transform_bounds(b: Aabb3, m: DMat4) -> Aabb3 {
    let c = m.transform_point3(b.center());
    let extent = (m.x_axis.truncate().abs() * b.size().x
        + m.y_axis.truncate().abs() * b.size().y
        + m.z_axis.truncate().abs() * b.size().z)
        * 0.5;
    Aabb3 {
        min: c - extent,
        max: c + extent,
    }
}

fn box_distance(a: Aabb3, b: Aabb3) -> f64 {
    (a.min - b.max).max(b.min - a.max).max(DVec3::ZERO).length()
}
fn ray_entry(b: Aabb3, o: DVec3, d: DVec3) -> Option<f64> {
    let (mut near, mut far) = (0.0_f64, f64::INFINITY);
    for i in 0..3 {
        if d[i] == 0. {
            if o[i] < b.min[i] || o[i] > b.max[i] {
                return None;
            }
        } else {
            let l = (b.min[i] - o[i]) / d[i];
            let h = (b.max[i] - o[i]) / d[i];
            near = near.max(l.min(h));
            far = far.min(l.max(h));
            if near > far {
                return None;
            }
        }
    }
    Some(near)
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Leaf(usize, usize),
    Split(usize, usize),
}
#[derive(Debug, Clone, Copy)]
struct Node {
    bounds: Aabb3,
    parent: Option<usize>,
    kind: Kind,
}

#[derive(Default, Debug, Clone)]
struct Tree {
    nodes: Vec<Node>,
    order: Vec<usize>,
    leaves: Vec<usize>,
}

impl Tree {
    fn build(boxes: &[Aabb3]) -> Self {
        let n = boxes.len();
        let mut t = Self {
            nodes: Vec::with_capacity(n),
            order: (0..n).collect(),
            leaves: vec![0; n],
        };
        if n > 0 {
            t.split(boxes, 0, n, None);
        }
        t
    }
    fn split(&mut self, boxes: &[Aabb3], start: usize, end: usize, parent: Option<usize>) -> usize {
        let ids = &mut self.order[start..end];
        let bounds = ids.iter().map(|&i| boxes[i]).reduce(Aabb3::union).unwrap();
        let id = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            parent,
            kind: Kind::Leaf(start, end),
        });
        if ids.len() <= 4 {
            for &i in ids.iter() {
                self.leaves[i] = id;
            }
        } else {
            let axis = bounds.size().max_position();
            let mid = ids.len() / 2;
            ids.select_nth_unstable_by(mid, |&a, &b| {
                boxes[a].center()[axis]
                    .total_cmp(&boxes[b].center()[axis])
                    .then(a.cmp(&b))
            });
            let left = self.split(boxes, start, start + mid, Some(id));
            let right = self.split(boxes, start + mid, end, Some(id));
            self.nodes[id].kind = Kind::Split(left, right);
        }
        id
    }
    fn update(&mut self, i: usize, bounds: &impl Fn(usize) -> Aabb3) {
        self.nodes[i].bounds = match self.nodes[i].kind {
            Kind::Split(a, b) => self.nodes[a].bounds.union(self.nodes[b].bounds),
            Kind::Leaf(s, e) => self.order[s..e]
                .iter()
                .map(|&i| bounds(i))
                .reduce(Aabb3::union)
                .unwrap(),
        }
    }
    fn refit(&mut self, ids: impl IntoIterator<Item = usize>, bounds: impl Fn(usize) -> Aabb3) {
        let mut dirty = BTreeSet::new();
        for id in ids {
            let mut next = Some(self.leaves[id]);
            while let Some(i) = next {
                if !dirty.insert(i) {
                    break;
                }
                next = self.nodes[i].parent;
            }
        }
        // Nodes are allocated in preorder, so children always precede parents here.
        for i in dirty.into_iter().rev() {
            self.update(i, &bounds);
        }
    }
    fn visit(
        &self,
        mut limit: f64,
        lower: impl Fn(Aabb3) -> Option<f64>,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        let Some(root) = self.nodes.first() else {
            return;
        };
        if lower(root.bounds).is_none_or(|d| d > limit) {
            return;
        }
        // Median splits bound the number of deferred siblings by the index bit width.
        let mut stack = [(0usize, 0.); usize::BITS as usize];
        let mut len = 1;
        while len > 0 {
            len -= 1;
            let (i, distance) = stack[len];
            if distance > limit {
                continue;
            }
            match self.nodes[i].kind {
                Kind::Split(a, b) => {
                    let start = len;
                    for child in [a, b] {
                        if let Some(d) = lower(self.nodes[child].bounds)
                            && d <= limit
                        {
                            stack[len] = (child, d);
                            len += 1;
                        }
                    }
                    if len == start + 2 && stack[start].1 < stack[start + 1].1 {
                        stack.swap(start, start + 1);
                    }
                }
                Kind::Leaf(s, e) => {
                    for &id in &self.order[s..e] {
                        limit = visit(id, limit);
                    }
                }
            }
        }
    }
    fn query(&self, b: Aabb3, exact: impl Fn(usize) -> Aabb3) -> Vec<usize> {
        let mut out = Vec::new();
        self.visit(
            0.,
            |a| overlaps(a, b).then_some(0.),
            |i, _| {
                if overlaps(exact(i), b) {
                    out.push(i);
                }
                0.
            },
        );
        out.sort_unstable();
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub triangle: usize,
    pub distance: f64,
    pub position: DVec3,
    pub normal: DVec3,
    pub barycentric: DVec3,
}

#[derive(Debug, Clone)]
pub struct MeshBlas {
    tree: Tree,
    positions: Vec<DVec3>,
    indices: Vec<[u32; 3]>,
    // Compressed vertex -> incident triangle lists for partial refits.
    offsets: Vec<usize>,
    incident: Vec<usize>,
}

fn tri_box(tri: Triangle) -> Aabb3 {
    Aabb3::from_points(&tri).unwrap()
}

impl MeshBlas {
    pub fn build(mesh: &TriMesh) -> Result<Self> {
        mesh.validate()?;
        let mut offsets = vec![0; mesh.positions.len() + 1];
        let boxes: Vec<_> = mesh
            .indices
            .iter()
            .map(|tri| {
                tri_box(tri.map(|v| {
                    offsets[v as usize + 1] += 1;
                    mesh.positions[v as usize]
                }))
            })
            .collect();
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut cursor = offsets.clone();
        let mut incident = vec![0; mesh.indices.len() * 3];
        for (i, tri) in mesh.indices.iter().enumerate() {
            for &v in tri {
                let next = &mut cursor[v as usize];
                incident[*next] = i;
                *next += 1;
            }
        }
        Ok(Self {
            tree: Tree::build(&boxes),
            positions: mesh.positions.clone(),
            indices: mesh.indices.clone(),
            offsets,
            incident,
        })
    }

    pub fn bounds(&self) -> Option<Aabb3> {
        self.tree.nodes.first().map(|n| n.bounds)
    }
    pub fn triangle(&self, i: usize) -> Triangle {
        self.indices[i].map(|v| self.positions[v as usize])
    }

    /// Positions must retain their original indexing. None updates all vertices.
    pub fn refit_from_positions(
        &mut self,
        positions: &[DVec3],
        dirty: Option<&[u32]>,
    ) -> Result<()> {
        if positions.len() != self.positions.len() {
            return Err(InvalidGeometry("refit requires unchanged vertex count"));
        }
        if let Some(ids) = dirty {
            if ids
                .iter()
                .any(|&i| positions.get(i as usize).is_none_or(|p| !p.is_finite()))
            {
                return Err(InvalidGeometry("invalid dirty vertex"));
            }
            for &i in ids {
                self.positions[i as usize] = positions[i as usize];
            }
            let faces = ids.iter().flat_map(|&i| {
                let i = i as usize;
                self.incident[self.offsets[i]..self.offsets[i + 1]]
                    .iter()
                    .copied()
            });
            self.tree.refit(faces, |i| {
                tri_box(self.indices[i].map(|v| self.positions[v as usize]))
            });
        } else {
            if !positions.iter().all(|p| p.is_finite()) {
                return Err(polykeel_core::PolykeelError::NonFinite);
            }
            self.positions.copy_from_slice(positions);
            for i in (0..self.tree.nodes.len()).rev() {
                self.tree.update(i, &|id| {
                    tri_box(self.indices[id].map(|v| positions[v as usize]))
                });
            }
        }
        Ok(())
    }

    pub fn query_aabb(&self, b: Aabb3) -> Vec<usize> {
        self.tree.query(b, |i| tri_box(self.triangle(i)))
    }

    /// Walk just the upper triangle of overlapping face bounds, without
    /// allocating/sorting a neighbor list per source face.
    pub fn visit_later_faces(
        &self,
        face: usize,
        padding: f64,
        mut visit: impl FnMut(usize, Triangle),
    ) {
        let region = expanded(tri_box(self.triangle(face)), padding);
        self.tree.visit(
            0.,
            |b| overlaps(b, region).then_some(0.),
            |j, _| {
                if j > face {
                    let candidate = self.triangle(j);
                    if overlaps(region, tri_box(candidate)) {
                        visit(j, candidate);
                    }
                }
                0.
            },
        );
    }

    pub fn raycast(&self, origin: DVec3, dir: DVec3, max_dist: f64) -> Option<RayHit> {
        self.cast(origin, dir.try_normalize()?, max_dist)
    }
    fn cast(&self, o: DVec3, d: DVec3, max_dist: f64) -> Option<RayHit> {
        let mut best: Option<RayHit> = None;
        self.tree.visit(
            max_dist,
            |b| ray_entry(b, o, d),
            |i, limit| {
                let tri = self.triangle(i);
                if let Some((t, barycentric)) = ray_triangle(o, d, tri)
                    && (t < limit || (t == limit && best.is_none_or(|h| i < h.triangle)))
                {
                    best = Some(RayHit {
                        triangle: i,
                        distance: t,
                        position: o + t * d,
                        normal: triangle_normal(tri),
                        barycentric,
                    });
                    return t;
                }
                limit
            },
        );
        best
    }

    /// Closest point in world metres, with weights in the original source
    /// corner order even under a reflection. For coincident hits prefer the
    /// matching side of the receiver face, then its interior, then triangle ID.
    pub fn closest_surface(
        &self,
        world: DMat4,
        p: DVec3,
        face_normal: DVec3,
        interior: DVec3,
        max_distance: f64,
    ) -> Option<RayHit> {
        let sign = world.determinant().signum();
        let mut best: Option<RayHit> = None;
        let mut rank = (f64::INFINITY, f64::INFINITY, usize::MAX);
        let mut closest = max_distance;
        const TIE: f64 = 1e-10;
        self.tree.visit(
            max_distance,
            |bounds| {
                let b = transform_bounds(bounds, world);
                Some(p.distance(p.clamp(b.min, b.max)))
            },
            |i, limit| {
                let tri = self.triangle(i).map(|v| world.transform_point3(v));
                let q = closest_on_triangle(p, tri);
                let distance = p.distance(q);
                if !distance.is_finite() || distance > limit {
                    return limit;
                }
                let [a, b, c] = tri;
                let (u, v, r) = (b - a, c - a, q - a);
                let n = u.cross(v);
                let Some(normal) = n.try_normalize().map(|n| n * sign) else {
                    return limit;
                };
                let x = r.cross(v).dot(n) / n.length_squared();
                let y = u.cross(r).dot(n) / n.length_squared();
                let weights = DVec3::new(1. - x - y, x, y).clamp(DVec3::ZERO, DVec3::ONE);
                let score = (
                    -normal.dot(face_normal),
                    interior.distance_squared(closest_on_triangle(interior, tri)),
                    i,
                );
                closest = closest.min(distance);
                if best.is_none_or(|hit| hit.distance > closest + TIE) || score < rank {
                    rank = score;
                    best = Some(RayHit {
                        triangle: i,
                        distance,
                        position: q,
                        normal,
                        barycentric: weights / weights.element_sum(),
                    });
                }
                (closest + TIE).min(max_distance)
            },
        );
        best
    }

    pub fn closest_point(&self, p: DVec3) -> Option<DVec3> {
        let mut best = None;
        self.tree.visit(
            f64::INFINITY,
            |b| Some(p.distance(p.clamp(b.min, b.max))),
            |i, limit| {
                let q = closest_on_triangle(p, self.triangle(i));
                let d = p.distance(q);
                if d < limit {
                    best = Some(q);
                    return d;
                }
                limit
            },
        );
        best
    }

    /// Strict interior for closed meshes. Merge shared-edge hits and reject boundary points.
    pub fn contains_point(&self, p: DVec3, eps: f64) -> bool {
        let Some(b) = self.bounds() else {
            return false;
        };
        if !p.cmpge(b.min).all()
            || !p.cmple(b.max).all()
            || self.closest_point(p).is_none_or(|q| q.distance(p) <= eps)
        {
            return false;
        }
        !self.parity_hits(p, eps, |_| 0).is_empty()
    }

    /// Returns one incident face for each closed component containing p.
    /// Callers filter out components they know to be open. A point touching
    /// an unrelated component must not mask a strict interior elsewhere.
    pub fn containing_components(
        &self,
        p: DVec3,
        eps: f64,
        label: impl Fn(usize) -> usize,
    ) -> Vec<(usize, usize)> {
        let mut hits = self.parity_hits(p, eps, &label);
        if !hits.is_empty() {
            let region = expanded(Aabb3 { min: p, max: p }, eps);
            self.tree.visit(
                0.,
                |b| overlaps(b, region).then_some(0.),
                |i, _| {
                    if p.distance_squared(closest_on_triangle(p, self.triangle(i))) <= eps * eps {
                        hits.retain(|&(component, _)| component != label(i));
                    }
                    0.
                },
            );
        }
        hits
    }

    fn parity_hits(
        &self,
        p: DVec3,
        eps: f64,
        label: impl Fn(usize) -> usize,
    ) -> Vec<(usize, usize)> {
        let d = DVec3::new(1., 0.578219, 0.217849).normalize();
        let mut hits = Vec::new();
        self.tree.visit(
            f64::INFINITY,
            |b| ray_entry(b, p, d),
            |i, limit| {
                if let Some((t, _)) = ray_triangle(p, d, self.triangle(i)) {
                    hits.push((label(i), t, i));
                }
                limit
            },
        );
        hits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        hits.dedup_by(|a, b| a.0 == b.0 && (a.1 - b.1).abs() <= eps);
        hits.chunk_by(|a, b| a.0 == b.0)
            .filter(|group| group.len() % 2 == 1)
            .map(|group| (group[0].0, group[0].2))
            .collect()
    }

    pub fn closest_segment(&self, a: DVec3, b: DVec3, world: DMat4) -> Option<ClosestPair> {
        let mut best = None;
        let line = Aabb3 {
            min: a.min(b),
            max: a.max(b),
        };
        self.tree.visit(
            f64::INFINITY,
            |bb| Some(box_distance(line, transform_bounds(bb, world))),
            |i, limit| {
                let p = segment_triangle(a, b, self.triangle(i).map(|v| world.transform_point3(v)));
                if p.distance() < limit {
                    best = Some(p);
                    return p.distance();
                }
                limit
            },
        );
        best
    }

    fn pairs(
        &self,
        other: &Self,
        a: DMat4,
        b: DMat4,
        mut limit: f64,
        mut visit: impl FnMut(usize, usize, f64) -> f64,
    ) {
        if self.bounds().is_none() || other.bounds().is_none() {
            return;
        }
        let mut stack = vec![(0, 0)];
        while let Some((i, j)) = stack.pop() {
            let (x, y) = (self.tree.nodes[i], other.tree.nodes[j]);
            let (bx, by) = (transform_bounds(x.bounds, a), transform_bounds(y.bounds, b));
            if box_distance(bx, by) > limit {
                continue;
            }
            match (x.kind, y.kind) {
                (Kind::Leaf(s, e), Kind::Leaf(t, f)) => {
                    for &u in &self.tree.order[s..e] {
                        for &v in &other.tree.order[t..f] {
                            limit = visit(u, v, limit);
                            if limit == 0. {
                                return;
                            }
                        }
                    }
                }
                (Kind::Split(l, r), Kind::Split(_, _)) if bx.diagonal() >= by.diagonal() => {
                    stack.extend([(l, j), (r, j)])
                }
                (_, Kind::Split(l, r)) => stack.extend([(i, l), (i, r)]),
                (Kind::Split(l, r), _) => stack.extend([(l, j), (r, j)]),
            }
        }
    }

    /// Stop at the first transverse crossing. Unlike intersect_blas this excludes
    /// boundary contact and does not allocate a list of every touching pair.
    pub fn first_crossing(&self, other: &Self, world: DMat4, other_world: DMat4) -> Option<DVec3> {
        let mut crossing = None;
        self.pairs(other, world, other_world, 1e-10, |i, j, eps| {
            let a = self.triangle(i).map(|p| world.transform_point3(p));
            let b = other.triangle(j).map(|p| other_world.transform_point3(p));
            if overlaps(tri_box(a), tri_box(b)) {
                crossing = triangle_crossing(a, b, eps);
                if crossing.is_some() {
                    return 0.;
                }
            }
            eps
        });
        crossing
    }

    /// Transform the other BLAS into self's coordinates. Includes touching triangles.
    pub fn intersect_blas(&self, other: &Self, rel_transform: DMat4) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.pairs(
            other,
            DMat4::IDENTITY,
            rel_transform,
            1e-10,
            |i, j, limit| {
                let a = self.triangle(i);
                let b = other.triangle(j).map(|p| rel_transform.transform_point3(p));
                if box_distance(tri_box(a), tri_box(b)) <= limit
                    && triangle_distance(a, b).distance() <= limit
                {
                    out.push((i, j));
                }
                limit
            },
        );
        out.sort_unstable();
        out
    }

    pub fn closest_pair(
        &self,
        other: &Self,
        world: DMat4,
        other_world: DMat4,
    ) -> Option<ClosestPair> {
        let mut best = None;
        self.pairs(other, world, other_world, f64::INFINITY, |i, j, limit| {
            let a = self.triangle(i).map(|p| world.transform_point3(p));
            let b = other.triangle(j).map(|p| other_world.transform_point3(p));
            if box_distance(tri_box(a), tri_box(b)) >= limit {
                return limit;
            }
            let p = triangle_distance(a, b);
            if p.distance() < limit {
                best = Some(p);
                return p.distance();
            }
            limit
        });
        best
    }
}

#[derive(Clone, Debug)]
struct Instance {
    key: AssemblyKey,
    bounds: Aabb3,
    blas: Arc<MeshBlas>,
    inverse: DMat4,
}

impl Instance {
    fn from_part(part: &PlacedPart) -> Result<Self> {
        Ok(Self {
            key: part.key.clone(),
            bounds: part.world_aabb,
            blas: part.blas.clone(),
            inverse: part.transform.matrix()?.inverse(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldRayHit {
    pub key: AssemblyKey,
    pub hit: RayHit,
}

#[derive(Default, Clone, Debug)]
pub struct WorldTlas {
    tree: Tree,
    instances: Vec<Instance>,
}

impl WorldTlas {
    pub fn build<'a>(parts: impl IntoIterator<Item = &'a PlacedPart>) -> Result<Self> {
        let mut instances = parts
            .into_iter()
            .map(Instance::from_part)
            .collect::<Result<Vec<_>>>()?;
        instances.sort_by(|a, b| a.key.cmp(&b.key));
        let tree = Tree::build(&instances.iter().map(|p| p.bounds).collect::<Vec<_>>());
        Ok(Self { tree, instances })
    }
    pub fn refit(&mut self, part: &PlacedPart) -> Result<()> {
        let id = self
            .instances
            .binary_search_by(|p| p.key.cmp(&part.key))
            .map_err(|_| InvalidGeometry("unknown TLAS instance"))?;
        self.instances[id] = Instance::from_part(part)?;
        self.tree.refit([id], |i| self.instances[i].bounds);
        Ok(())
    }
    pub fn query_aabb_instances(&self, b: Aabb3) -> Vec<AssemblyKey> {
        self.tree
            .query(b, |i| self.instances[i].bounds)
            .into_iter()
            .map(|i| self.instances[i].key.clone())
            .collect()
    }
    pub fn query_overlapping_pairs(&self) -> Vec<(AssemblyKey, AssemblyKey)> {
        let mut pairs = Vec::new();
        for (i, p) in self.instances.iter().enumerate() {
            for j in self.tree.query(p.bounds, |j| self.instances[j].bounds) {
                if j > i {
                    pairs.push((p.key.clone(), self.instances[j].key.clone()));
                }
            }
        }
        pairs
    }
    pub fn raycast_world(&self, origin: DVec3, dir: DVec3, max_dist: f64) -> Option<WorldRayHit> {
        self.raycast_filtered(origin, dir, max_dist, |_| true)
    }
    pub fn raycast_filtered(
        &self,
        origin: DVec3,
        dir: DVec3,
        max_dist: f64,
        accept: impl Fn(&AssemblyKey) -> bool,
    ) -> Option<WorldRayHit> {
        let d = dir.try_normalize()?;
        let mut best: Option<WorldRayHit> = None;
        self.tree.visit(
            max_dist,
            |b| ray_entry(b, origin, d),
            |i, limit| {
                let p = &self.instances[i];
                if !accept(&p.key) {
                    return limit;
                }
                let inv = p.inverse;
                if let Some(mut hit) = p.blas.cast(
                    inv.transform_point3(origin),
                    inv.transform_vector3(d),
                    limit,
                ) && (hit.distance < limit || best.as_ref().is_none_or(|h| p.key < h.key))
                {
                    hit.position = origin + hit.distance * d;
                    hit.normal = inv
                        .transpose()
                        .transform_vector3(hit.normal)
                        .normalize_or_zero();
                    best = Some(WorldRayHit {
                        key: p.key.clone(),
                        hit,
                    });
                    return hit.distance;
                }
                limit
            },
        );
        best
    }
}
