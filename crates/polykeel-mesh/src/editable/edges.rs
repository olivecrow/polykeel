//! Edges are ordered by their two vertex IDs. Keep the immutable list intact.
//! A dirty band shadows just the edges whose first endpoint is in that band.
//! The cumulative live and base ends allow binary search in either direction.

use super::*;

const BAND: u32 = 32;
const BLOCK: usize = 256;

#[derive(Clone, Copy, Debug)]
struct EdgeRange {
    length: [f64; 2],
    min_cosine: f64,
}
impl EdgeRange {
    fn new(length: f64, adjacent: Option<[DVec3; 2]>) -> Self {
        let min_cosine = match adjacent {
            None => 2.0, // No dihedral for a wire, boundary or non-manifold edge.
            Some([a, b]) if a == b => 1.0,
            Some([a, b]) => {
                let dot = a.dot(b) / (a.length_squared() * b.length_squared()).sqrt();
                if dot.is_finite() { dot } else { -1.0 }
            }
        };
        Self {
            length: [length; 2],
            min_cosine,
        }
    }
    fn union(self, other: Self) -> Self {
        Self {
            length: [
                self.length[0].min(other.length[0]),
                self.length[1].max(other.length[1]),
            ],
            min_cosine: self.min_cosine.min(other.min_cosine),
        }
    }
}

#[derive(Debug)]
pub(super) struct EdgeTable {
    pub(super) keys: Vec<Edge>,
    pub(super) boundary: Vec<u32>,
    properties: BlockTree<EdgeRange>,
    // Parallel strips may end in a partial block. Consecutive offsets
    // preserve exact property ranges and deterministic global edge IDs.
    block_offsets: Vec<u32>,
}

impl Base<'_> {
    pub(super) fn edges(&self) -> &[Edge] {
        &self.edge_table().keys
    }

    pub(super) fn edge_table(&self) -> &EdgeTable {
        self.edges.get_or_init(|| {
            let adj = self.incidence();
            use rayon::prelude::*;
            let positions = self.positions();
            let build = |vertices: std::ops::Range<u32>| {
                let mut keys = Vec::with_capacity(vertices.len().saturating_mul(3));
                let mut blocks = Vec::<EdgeRange>::new();
                let mut boundary = Vec::new();
                ordered_edges(
                    vertices,
                    |v| adj.fan(v),
                    |f| self.vertices(f),
                    |v| positions[v as usize],
                    &self.wires,
                    |edge, open, range| {
                        if open {
                            boundary.push(keys.len() as u32);
                        }
                        if keys.len().is_multiple_of(BLOCK) {
                            blocks.push(range);
                        } else {
                            let block = blocks.last_mut().unwrap();
                            *block = block.union(range);
                        }
                        keys.push(edge);
                    },
                );
                (keys, boundary, blocks)
            };
            let n = positions.len() as u32;
            let mut offsets = vec![];
            let (keys, boundary, blocks) = if n < 131_072 {
                let result = build(0..n);
                offsets.extend((0..result.0.len() as u32).step_by(BLOCK));
                result
            } else {
                let mut keys = Vec::with_capacity(
                    adj.faces.len() / 2 + adj.faces.len() / 64 + self.wires.len() + 16,
                );
                let mut boundary = Vec::new();
                let mut blocks = Vec::new();
                // Thread-local strips own consecutive first endpoints. Merge
                // in order and bound scratch even on very large surfaces.
                const STRIP: u32 = 32_768;
                for start in (0..n).step_by(STRIP as usize * 32) {
                    let count = (n - start).div_ceil(STRIP).min(32);
                    let bands: Vec<_> = (0..count)
                        .into_par_iter()
                        .map(|i| {
                            let from = start + i * STRIP;
                            build(from..from.saturating_add(STRIP).min(n))
                        })
                        .collect();
                    for (part, open, ranges) in bands {
                        let first = keys.len() as u32;
                        offsets.extend((0..part.len() as u32).step_by(BLOCK).map(|j| first + j));
                        blocks.extend(ranges);
                        boundary.extend(open.into_iter().map(|j| first + j));
                        keys.extend_from_slice(&part);
                    }
                }
                (keys, boundary, blocks)
            };
            offsets.push(keys.len() as u32);
            EdgeTable {
                keys,
                boundary,
                block_offsets: offsets,
                properties: BlockTree::new(blocks, EdgeRange::union),
            }
        })
    }
}

fn ordered_edges<'a>(
    vertices: std::ops::Range<u32>,
    fan: impl Fn(u32) -> &'a [u32],
    ring: impl Fn(u32) -> &'a [u32],
    point: impl Fn(u32) -> DVec3 + Copy,
    wires: &WireEdges,
    mut emit: impl FnMut(Edge, bool, EdgeRange),
) {
    // Both the immutable table and dirty bands use the same fan walk. Keep
    // incident IDs until we have recorded boundary status and the dihedral.
    let normal = |f| crate::area_vector(ring(f), point);
    let mut ends = vec![];
    for a in vertices {
        ends.clear();
        for &i in fan(a) {
            surface_neighbors(ring(i), a, |b| {
                if b > a {
                    ends.push((b, i));
                }
            });
        }
        if !wires.is_empty() {
            ends.extend(
                wires
                    .neighbors(a)
                    .iter()
                    .filter(|&&b| b > a)
                    .map(|&b| (b, u32::MAX)),
            );
        }
        ends.sort_unstable();
        for group in ends.chunk_by(|x, y| x.0 == y.0) {
            let b = group[0].0;
            let boundary = group.len() == 1 && group[0].1 != u32::MAX;
            let adjacent = match group {
                [(_, i), (_, j)] if *j != u32::MAX => Some([normal(*i), normal(*j)]),
                _ => None,
            };
            let range = EdgeRange::new(point(a).distance(point(b)), adjacent);
            emit((a, b), boundary, range);
        }
    }
}

fn surface_neighbors(ids: &[u32], v: u32, mut emit: impl FnMut(u32)) {
    if let &[a, b, c] = ids {
        let (prev, next) = if v == a {
            (c, b)
        } else if v == b {
            (a, c)
        } else {
            (b, a)
        };
        emit(prev);
        emit(next);
        return;
    }
    let i = ids.iter().position(|&u| u == v).unwrap();
    emit(ids[(i + ids.len() - 1) % ids.len()]);
    emit(ids[(i + 1) % ids.len()]);
}

#[derive(Debug)]
struct BandEdges {
    keys: Vec<Edge>,
    range: Option<EdgeRange>,
    boundary: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Band {
    group: u32,
    base_start: usize,
    base_end: usize,
    live_start: usize,
    data: Arc<BandEdges>,
}
impl Band {
    fn new(m: &EditableMesh<'_>, group: u32) -> Self {
        let base = m.base.edges();
        let start = group * BAND;
        let mut keys = vec![];
        let mut boundary = vec![];
        let mut range = None::<EdgeRange>;
        ordered_edges(
            start..m.next_vertex.min(start.saturating_add(BAND)),
            |v| m.incident_faces(v),
            |f| m.face_vertices(f).unwrap(),
            |v| m.point(v).unwrap(),
            &m.wires,
            |e, open, r| {
                if open {
                    boundary.push(keys.len() as u32);
                }
                keys.push(e);
                range = Some(range.map_or(r, |curr| curr.union(r)));
            },
        );
        Self {
            group,
            base_start: base.partition_point(|e| e.0 / BAND < group),
            base_end: base.partition_point(|e| e.0 / BAND <= group),
            live_start: 0,
            data: Arc::new(BandEdges {
                keys,
                range,
                boundary,
            }),
        }
    }
    fn live_end(&self) -> usize {
        self.live_start + self.data.keys.len()
    }
}

#[derive(Debug, Default)]
pub(super) struct EdgeChanges {
    bands: Vec<Band>,
}

impl EdgeChanges {
    pub(super) fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    fn updated(
        &self,
        m: &EditableMesh<'_>,
        previous: Option<&EditableMesh<'_>>,
        dirty: impl Iterator<Item = u32>,
    ) -> Self {
        let mut changed = BTreeSet::new();
        for id in dirty {
            let old = match previous {
                Some(p) => p.face_vertices(id),
                None => ((id as usize) < m.base.face_count()).then(|| m.base.vertices(id)),
            };
            for ids in old.into_iter().chain(m.face_vertices(id)) {
                changed.extend(ids.iter().map(|v| v / BAND));
            }
        }
        let before = previous.map_or(&m.base.wires, |p| &p.wires);
        for (a, _) in m
            .wires
            .difference(before)
            .chain(before.difference(&m.wires))
        {
            changed.insert(a / BAND);
        }
        let mut bands: Vec<_> = self
            .bands
            .iter()
            .filter(|b| !changed.contains(&b.group))
            .cloned()
            .collect();
        bands.extend(changed.into_iter().map(|g| Band::new(m, g)));
        bands.sort_unstable_by_key(|b| b.group);
        let (mut base, mut live) = (0, 0);
        for b in &mut bands {
            b.live_start = live + (b.base_start - base);
            (base, live) = (b.base_end, b.live_end());
        }
        Self { bands }
    }
}

impl EditableMesh<'_> {
    pub fn surface_neighbors(&self, vertex: u32) -> Vec<u32> {
        let mut result = vec![];
        for &i in self.incident_faces(vertex) {
            surface_neighbors(self.face_vertices(i).unwrap(), vertex, |b| result.push(b));
        }
        result.sort_unstable();
        result.dedup();
        result
    }

    pub(super) fn inherit_edges(&mut self, previous: &Self, dirty: &[u32]) {
        if self.edge_changes.get().is_none()
            && let Some(cached) = previous.edge_changes.get()
        {
            let updated = cached.updated(self, Some(previous), dirty.iter().copied());
            self.edge_changes = Arc::new(OnceLock::from(updated));
        }
    }

    pub(super) fn order(&self) -> &EdgeChanges {
        self.edge_changes.get_or_init(|| {
            EdgeChanges::default().updated(self, None, self.faces.iter().map(|(i, _)| i))
        })
    }

    pub fn edge_count(&self) -> usize {
        let n = self.base.edges().len();
        self.order()
            .bands
            .last()
            .map_or(n, |b| b.live_end() + n - b.base_end)
    }

    pub fn edge_at(&self, id: u32) -> Option<Edge> {
        let i = id as usize;
        let bands = &self.order().bands;
        let before = bands.partition_point(|b| b.live_start <= i);
        let j = if let Some(b) = bands[..before].last() {
            if i < b.live_end() {
                return Some(b.data.keys[i - b.live_start]);
            }
            b.base_end + (i - b.live_end())
        } else {
            i
        };
        self.base.edges().get(j).copied()
    }

    pub fn edge_id(&self, (a, b): Edge) -> Option<u32> {
        let key = edge_key(a, b);
        let group = key.0 / BAND;
        let bands = &self.order().bands;
        let before = bands.partition_point(|b| b.group <= group);
        let (live, base) = if let Some(b) = bands[..before].last() {
            if b.group == group {
                return b
                    .data
                    .keys
                    .binary_search(&key)
                    .ok()
                    .map(|i| (b.live_start + i) as u32);
            }
            (b.live_end(), b.base_end)
        } else {
            (0, 0)
        };
        self.base
            .edges()
            .binary_search(&key)
            .ok()
            .map(|i| (live + (i - base)) as u32)
    }

    fn property_edges(&self, accept: impl Fn(&EdgeRange) -> bool) -> Option<Vec<u32>> {
        let table = self.base.edge_table();
        // Check selectivity before translating base edge IDs into live ranks.
        // A broad length range plus nearest() should go straight to the BVH.
        let mut blocks = vec![];
        if !table.properties.visit(&accept, |i| {
            blocks.push(i);
            blocks.len() <= properties::MAX_PLAN / BLOCK
        }) {
            return None;
        }
        let mut hits = Vec::with_capacity(blocks.len() * BLOCK);
        for i in blocks {
            let start = table.block_offsets[i] as usize;
            let end = table.block_offsets[i + 1] as usize;
            if self.order().is_empty() {
                hits.extend(start as u32..end as u32);
            } else {
                hits.extend(
                    table.keys[start..end]
                        .iter()
                        .filter_map(|&e| self.edge_id(e)),
                );
            }
        }
        for band in &self.order().bands {
            if band.data.range.as_ref().is_some_and(&accept) {
                hits.extend((band.live_start..band.live_end()).map(|i| i as u32));
                if hits.len() > properties::MAX_PLAN {
                    return None;
                }
            }
        }
        hits.sort_unstable();
        hits.dedup();
        Some(hits)
    }

    pub fn boundary_candidates(&self) -> Vec<u32> {
        let base = self.base.edge_table();
        if self.order().is_empty() {
            return base.boundary.clone();
        }
        let mut ids = base
            .boundary
            .iter()
            .filter_map(|&i| self.edge_id(base.keys[i as usize]))
            .collect::<Vec<_>>();
        for b in &self.order().bands {
            ids.extend(b.data.boundary.iter().map(|&i| b.live_start as u32 + i));
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn length_candidates(&self, min: Option<f64>, max: Option<f64>) -> Option<Vec<u32>> {
        let mut hits = self.property_edges(|r| {
            min.is_none_or(|lo| lo <= r.length[1]) && max.is_none_or(|hi| hi >= r.length[0])
        })?;
        // A wire can move without invalidating a surface loop.
        if !self.wires.is_empty() {
            hits.extend(self.wires.iter().filter_map(|e| self.edge_id(e)));
            hits.sort_unstable();
            hits.dedup();
        }
        Some(hits)
    }

    pub fn sharp_candidates(&self, degrees: f64) -> Option<Vec<u32>> {
        let threshold = degrees.to_radians().cos() + 1e-9;
        self.property_edges(|r| r.min_cosine <= threshold)
    }
}
