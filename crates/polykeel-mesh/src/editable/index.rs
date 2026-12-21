use super::*;

/// Compressed vertex -> face incidence. Costs one u32 per corner plus one
/// per vertex. It is enough to recover an exact edge fan across page borders.
#[derive(Debug)]
pub(super) struct Incidence {
    offsets: Vec<u32>,
    pub(super) unused: Vec<u32>,
    pub(super) faces: Vec<u32>,
}
impl Incidence {
    fn new(base: &Base<'_>) -> Self {
        let mut offsets = vec![0u32; base.positions().len() + 1];
        for f in 0..base.face_count() as u32 {
            for &v in base.vertices(f) {
                offsets[v as usize] += 1;
            }
        }
        let mut total = 0;
        for n in &mut offsets {
            total += *n;
            *n = total;
        }
        let mut faces = vec![0; total as usize];
        for f in (0..base.face_count() as u32).rev() {
            for &v in base.vertices(f) {
                let cursor = &mut offsets[v as usize];
                *cursor -= 1;
                faces[*cursor as usize] = f;
            }
        }
        let unused = offsets
            .windows(2)
            .enumerate()
            .filter_map(|(i, s)| (s[0] == s[1]).then_some(i as u32))
            .collect();
        Self {
            offsets,
            faces,
            unused,
        }
    }
    pub(super) fn fan(&self, v: u32) -> &[u32] {
        let i = v as usize;
        &self.faces[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }
}

impl Base<'_> {
    pub(super) fn incidence(&self) -> &Incidence {
        self.incidence.get_or_init(|| Incidence::new(self))
    }
}

impl EditableMesh<'_> {
    #[inline]
    pub fn incident_faces(&self, v: u32) -> &[u32] {
        if let Some(fan) = self.fans.get(v) {
            return fan;
        }
        if v as usize >= self.base.positions().len() {
            return &[];
        }
        self.base.incidence().fan(v)
    }
    fn edge_fan(&self, (a, b): Edge) -> impl Iterator<Item = u32> + '_ {
        let key = edge_key(a, b);
        let x = self.incident_faces(a);
        let y = self.incident_faces(b);
        let (fan, other) = if x.len() < y.len() { (x, b) } else { (y, a) };
        fan.iter().copied().filter(move |&i| {
            self.face_vertices(i).is_some_and(|vs| {
                // A triangle already contains the fan center by construction.
                if vs.len() == 3 && a != b {
                    vs.contains(&other)
                } else {
                    loop_edges(vs).any(|e| e == key)
                }
            })
        })
    }
    pub fn edge_faces(&self, edge: Edge) -> Vec<u32> {
        self.edge_fan(edge).collect()
    }
    pub fn has_edge(&self, edge: Edge) -> bool {
        self.wires.contains(&edge) || self.edge_fan(edge).next().is_some()
    }

    /// A vertex-connected island. Distinct indices at identical positions do
    /// not join. All three element domains use the same component labels.
    pub fn island(&self, v: u32) -> Result<u32> {
        self.point(v).ok_or(Invalid("unknown island seed"))?;
        Ok(self.islands.get_or_init(|| Islands::new(self)).root(v))
    }

    /// Optional one-time preparation. Otherwise each index is lazy.
    pub fn prepare_queries(&self) {
        for index in QueryIndex::ALL {
            self.prepare_index(index);
        }
    }
    pub fn prepare_index(&self, index: QueryIndex) {
        match index {
            QueryIndex::Topology => {
                self.base.edges();
            }
            QueryIndex::Properties => {
                self.base
                    .properties
                    .get_or_init(|| FaceRange::build(&self.base));
            }
            QueryIndex::Islands => {
                self.islands.get_or_init(|| Islands::new(self));
            }
            QueryIndex::Vertices => {
                self.spatial_index(true);
            }
            QueryIndex::Faces => {
                self.spatial_index(false);
            }
        }
    }

    fn spatial_index(&self, vertices: bool) -> &SpatialIndex {
        let base = &self.base;
        let point = |v: u32| {
            let p = base.positions()[v as usize];
            Aabb3 { min: p, max: p }
        };
        if vertices {
            base.vertex_bounds
                .get_or_init(|| SpatialIndex::build(base.positions().len() as u32, point))
        } else {
            base.face_bounds.get_or_init(|| {
                SpatialIndex::build(base.face_count() as u32, |f| {
                    let vs = base.vertices(f);
                    vs[1..].iter().fold(point(vs[0]), |b, &v| b.union(point(v)))
                })
            })
        }
    }

    /// Exact intersection with the AABB of all live points, including loose
    /// vertices. A scope can intersect the middle of a part without touching a
    /// single vertex. Track the six independent inequalities, not point hits.
    pub fn vertex_bounds_overlap(&self, query: Aabb3) -> bool {
        let Some(index) = self.base.vertex_bounds.get() else {
            // Do not force a Morton sort when the caller chose lazy loading.
            let mut found = 0;
            return self.vertex_ids().any(|i| {
                found |= coverage(self.point_bounds(i).unwrap(), query);
                found == FULL
            });
        };
        if self.points.len() == 0 {
            return index
                .tree
                .levels
                .last()
                .is_some_and(|root| overlaps(root[0], query));
        }
        // A cached node may contain a moved/deleted extremum. Use it only
        // for pruning. Require a live witness for every remaining side.
        let found = std::cell::Cell::new(0);
        let relevant = |b| coverage(b, query) & !found.get() != 0;
        let include = |b| found.set(found.get() | coverage(b, query));
        self.visit_changed(true, relevant, |_, b| include(b));
        if found.get() != FULL {
            let points = self.base.positions();
            index.tree.visit(
                |b| relevant(*b),
                |leaf| {
                    for &v in index.leaf(leaf) {
                        if self.points.get(v).is_none() {
                            let p = points[v as usize];
                            include(Aabb3 { min: p, max: p });
                            if found.get() == FULL {
                                return false;
                            }
                        }
                    }
                    true
                },
            );
        }
        found.get() == FULL
    }

    fn point_bounds(&self, i: u32) -> Option<Aabb3> {
        self.point(i).map(|p| Aabb3 { min: p, max: p })
    }
    fn face_bounds(&self, i: u32) -> Option<Aabb3> {
        self.face_vertices(i)?
            .iter()
            .filter_map(|&v| self.point_bounds(v))
            .reduce(Aabb3::union)
    }
    fn visit_changed(
        &self,
        vertices: bool,
        accept: impl Fn(Aabb3) -> bool,
        mut visit: impl FnMut(u32, Aabb3),
    ) {
        if vertices {
            self.points.visit(
                |v| v.map(|p| Aabb3 { min: p, max: p }),
                Aabb3::union,
                |b| accept(*b),
                |i, v| {
                    if let Some(p) = *v {
                        visit(i, Aabb3 { min: p, max: p });
                    }
                },
            );
        } else {
            self.faces.visit(
                |f| self.face_summary(f),
                FaceSummary::union,
                |s| accept(s.bounds),
                |i, f| {
                    if f.is_some()
                        && let Some(b) = self.face_bounds(i)
                    {
                        visit(i, b);
                    }
                },
            );
        }
    }
    fn in_base(&self, i: u32, vertices: bool) -> bool {
        if vertices {
            self.points.get(i).is_none()
        } else {
            self.faces.get(i).is_none()
        }
    }

    /// Search the closest leaves first. The caller returns the best accepted
    /// distance so far. Rejected candidates never prematurely stop a search.
    /// Edge centers can use the enclosing face boxes plus separate wires.
    pub fn visit_nearest(
        &self,
        vertices: bool,
        lower: impl Fn(Aabb3) -> f64,
        mut visit: impl FnMut(u32) -> Result<f64>,
    ) -> Result<()> {
        let idx = self.spatial_index(vertices);
        let mut best = f64::INFINITY;
        let mut stack = vec![];
        if let Some(root) = idx.tree.levels.last() {
            stack.push((lower(root[0]), idx.tree.levels.len() - 1, 0));
        }
        while let Some((distance, level, i)) = stack.pop() {
            if distance > best {
                continue;
            }
            if level == 0 {
                for &id in idx.leaf(i) {
                    if self.in_base(id, vertices) {
                        best = best.min(visit(id)?);
                    }
                }
            } else {
                let children = &idx.tree.levels[level - 1];
                let start = stack.len();
                for (offset, b) in children[i * FANOUT..].iter().take(FANOUT).enumerate() {
                    let j = i * FANOUT + offset;
                    let d = lower(*b);
                    if d <= best {
                        stack.push((d, level - 1, j));
                    }
                }
                stack[start..].sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            }
        }
        let mut edits = vec![];
        self.visit_changed(
            vertices,
            |b| lower(b) <= best,
            |i, b| {
                let d = lower(b);
                if d <= best {
                    edits.push((d, i));
                }
            },
        );
        edits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (d, i) in edits {
            if d > best {
                break;
            }
            best = best.min(visit(i)?);
        }
        Ok(())
    }

    /// Return a superset or None if the caller should try a cheaper index.
    /// Never let a large box build a mesh-sized list just to intersect it
    /// with a handful of known IDs. Test dirty records in their current bounds.
    pub fn candidates(&self, bounds: Aabb3, vertices: bool, limit: usize) -> Option<Vec<u32>> {
        // Prune individual records at partial leaves before resolving island
        // labels, attributes and user guards. The overlay is handled below.
        let points = self.base.positions();
        let mut hits = self
            .spatial_index(vertices)
            .candidates(bounds, limit, |id| {
                if vertices {
                    let p = points[id as usize];
                    return overlaps(Aabb3 { min: p, max: p }, bounds);
                }
                let mut found = 0;
                self.base.vertices(id).iter().any(|&v| {
                    let p = points[v as usize];
                    found |= coverage(Aabb3 { min: p, max: p }, bounds);
                    found == FULL
                })
            })?;
        hits.retain(|&i| self.in_base(i, vertices));
        self.visit_changed(
            vertices,
            |b| overlaps(b, bounds),
            |id, b| {
                if hits.len() <= limit && overlaps(b, bounds) {
                    hits.push(id);
                }
            },
        );
        if hits.len() > limit {
            return None;
        }
        hits.sort_unstable();
        Some(hits)
    }

    pub fn edge_candidates(&self, bounds: Aabb3, limit: usize) -> Option<Vec<u32>> {
        let mut ids = vec![];
        let budget = limit.checked_sub(self.wires.len())?;
        let faces = self.candidates(bounds, false, budget / 3)?;
        for f in faces {
            ids.extend(loop_edges(self.face_vertices(f).unwrap()).filter_map(|e| self.edge_id(e)));
            if ids.len() > budget {
                return None;
            }
        }
        ids.extend(self.wires.iter().filter_map(|e| self.edge_id(e)));
        ids.sort_unstable();
        ids.dedup();
        Some(ids)
    }
}

const LEAF: usize = 32;
const FANOUT: usize = 16;

/// The same packed fan-out and conservative traversal serve both position
/// bounds and face property ranges. A callback can stop an oversized plan.
#[derive(Debug)]
pub(super) struct BlockTree<B> {
    levels: Vec<Vec<B>>,
}
impl<B: Copy> BlockTree<B> {
    pub(super) fn new(leaves: Vec<B>, union: impl Fn(B, B) -> B) -> Self {
        if leaves.is_empty() {
            return Self { levels: vec![] };
        }
        let mut levels = vec![leaves];
        while levels.last().unwrap().len() > 1 {
            let next = levels
                .last()
                .unwrap()
                .chunks(FANOUT)
                .map(|b| b.iter().copied().reduce(&union).unwrap())
                .collect();
            levels.push(next);
        }
        Self { levels }
    }
    pub(super) fn visit(
        &self,
        accept: impl Fn(&B) -> bool,
        mut leaf: impl FnMut(usize) -> bool,
    ) -> bool {
        if self.levels.is_empty() {
            return true;
        }
        let mut stack = vec![(self.levels.len() - 1, 0)];
        while let Some((level, i)) = stack.pop() {
            if !accept(&self.levels[level][i]) {
                continue;
            }
            if level == 0 {
                if !leaf(i) {
                    return false;
                }
            } else {
                let end = ((i + 1) * FANOUT).min(self.levels[level - 1].len());
                stack.extend((i * FANOUT..end).map(|child| (level - 1, child)));
            }
        }
        true
    }
}

/// A packed hierarchy over Morton-ordered element IDs. Store full precision
/// bounds, so quantization can change traversal cost but never membership.
#[derive(Debug)]
pub(super) struct SpatialIndex {
    order: Vec<u32>,
    tree: BlockTree<Aabb3>,
}

fn spread(mut n: u32) -> u32 {
    n = (n | (n << 16)) & 0x030000ff;
    n = (n | (n << 8)) & 0x0300f00f;
    n = (n | (n << 4)) & 0x030c30c3;
    (n | (n << 2)) & 0x09249249
}
const FULL: u32 = 0b111111;
fn coverage(b: Aabb3, query: Aabb3) -> u32 {
    b.min.cmple(query.max).bitmask() | (b.max.cmpge(query.min).bitmask() << 3)
}

fn overlaps(a: Aabb3, b: Aabb3) -> bool {
    a.min.cmple(b.max).all() && b.min.cmple(a.max).all()
}

impl SpatialIndex {
    fn build(n: u32, bounds: impl Fn(u32) -> Aabb3 + Sync) -> Self {
        use rayon::prelude::*;
        let parallel = n >= 131_072;
        let scene = if parallel {
            (0..n)
                .into_par_iter()
                .with_min_len(8192)
                .map(&bounds)
                .reduce_with(Aabb3::union)
        } else {
            (0..n).map(&bounds).reduce(Aabb3::union)
        };
        let Some(scene) = scene else {
            return Self {
                order: vec![],
                tree: BlockTree::new(vec![], Aabb3::union),
            };
        };
        let scale = 1023. / scene.size().max(DVec3::splat(f64::MIN_POSITIVE));
        let key = |i| {
            let p = (bounds(i).center() - scene.min) * scale;
            let [x, y, z] = p.to_array().map(|v| spread((v as u32).min(1023)));
            (u64::from(x | y << 1 | z << 2) << 32) | u64::from(i)
        };
        let mut keys: Vec<_> = if parallel {
            (0..n).into_par_iter().with_min_len(8192).map(key).collect()
        } else {
            (0..n).map(key).collect()
        };
        if parallel {
            keys.par_sort_unstable();
        } else {
            keys.sort_unstable();
        }
        let order: Vec<_> = keys.into_iter().map(|key| key as u32).collect();
        let leaf = |ids: &[u32]| {
            ids.iter()
                .copied()
                .map(&bounds)
                .reduce(Aabb3::union)
                .unwrap()
        };
        let leaves = if parallel {
            order.par_chunks(LEAF).with_min_len(256).map(leaf).collect()
        } else {
            order.chunks(LEAF).map(leaf).collect()
        };
        Self {
            order,
            tree: BlockTree::new(leaves, Aabb3::union),
        }
    }
    fn leaf(&self, i: usize) -> &[u32] {
        &self.order[i * LEAF..((i + 1) * LEAF).min(self.order.len())]
    }
    fn candidates(
        &self,
        bounds: Aabb3,
        limit: usize,
        accept: impl Fn(u32) -> bool,
    ) -> Option<Vec<u32>> {
        if self.order.len() > limit
            && let Some(root) = self.tree.levels.last().map(|level| level[0])
            && bounds.min.cmple(root.min).all()
            && bounds.max.cmpge(root.max).all()
        {
            return None;
        }
        let mut result = vec![];
        let complete = self.tree.visit(
            |b| overlaps(*b, bounds),
            |i| {
                let leaf = self.tree.levels[0][i];
                if bounds.min.cmple(leaf.min).all() && bounds.max.cmpge(leaf.max).all() {
                    result.extend_from_slice(self.leaf(i));
                } else {
                    result.extend(self.leaf(i).iter().copied().filter(|&id| accept(id)));
                }
                result.len() <= limit
            },
        );
        complete.then_some(result)
    }
}
