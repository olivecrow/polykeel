//! Conservative property ranges over contiguous immutable face blocks.
//! Exact predicates run on each remaining element, including modified faces.
use super::*;

const BLOCK: u32 = 256;
pub(super) const MAX_PLAN: usize = 262_144;

#[derive(Clone, Copy, Debug)]
pub struct FaceRange {
    pub normals: Aabb3,
    pub area: [f64; 2],
    pub sides: [usize; 2],
}
impl FaceRange {
    fn union(self, rhs: Self) -> Self {
        Self {
            normals: self.normals.union(rhs.normals),
            area: [self.area[0].min(rhs.area[0]), self.area[1].max(rhs.area[1])],
            sides: [
                self.sides[0].min(rhs.sides[0]),
                self.sides[1].max(rhs.sides[1]),
            ],
        }
    }
    fn measure(ids: &[u32], point: impl Fn(u32) -> DVec3) -> Self {
        let n = crate::area_vector(ids, point);
        let area = n.length() * 0.5;
        let unit = n.normalize_or_zero();
        Self {
            normals: Aabb3 {
                min: unit,
                max: unit,
            },
            area: [area; 2],
            sides: [ids.len(); 2],
        }
    }

    pub(super) fn build(base: &Base<'_>) -> BlockTree<Self> {
        use rayon::prelude::*;
        let count = base.face_count() as u32;
        let block = |i: u32| {
            let first = i * BLOCK;
            (first..first.saturating_add(BLOCK).min(count))
                .map(|f| Self::measure(base.vertices(f), |v| base.positions()[v as usize]))
                .reduce(Self::union)
                .unwrap()
        };
        let chunks = 0..count.div_ceil(BLOCK);
        let ranges = if count >= 131_072 {
            chunks.into_par_iter().with_min_len(32).map(block).collect()
        } else {
            chunks.map(block).collect()
        };
        BlockTree::new(ranges, Self::union)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FaceSummary {
    pub(super) bounds: Aabb3,
    range: FaceRange,
}
impl FaceSummary {
    pub(super) fn union(self, other: Self) -> Self {
        Self {
            bounds: self.bounds.union(other.bounds),
            range: self.range.union(other.range),
        }
    }
}

impl EditableMesh<'_> {
    pub(super) fn face_summary(&self, f: &Option<Arc<PolyFace>>) -> Option<FaceSummary> {
        let ids = &f.as_ref()?.vertices;
        let bounds = ids
            .iter()
            .map(|&v| {
                let p = self.point(v).unwrap();
                Aabb3 { min: p, max: p }
            })
            .reduce(Aabb3::union)?;
        Some(FaceSummary {
            bounds,
            range: FaceRange::measure(ids, |v| self.point(v).unwrap()),
        })
    }

    pub fn property_candidates(&self, accept: impl Fn(&FaceRange) -> bool) -> Option<Vec<u32>> {
        let mut hits = vec![];
        let blocks = self
            .base
            .properties
            .get_or_init(|| FaceRange::build(&self.base));
        let n = self.base.face_count() as u32;
        if !blocks.visit(&accept, |i| {
            let start = i as u32 * BLOCK;
            hits.extend(start..n.min(start.saturating_add(BLOCK)));
            hits.len() <= MAX_PLAN
        }) {
            return None;
        }
        hits.retain(|&i| self.faces.get(i).is_none());
        self.faces.visit(
            |f| self.face_summary(f),
            FaceSummary::union,
            |s| accept(&s.range),
            |i, f| {
                if f.is_some() {
                    hits.push(i);
                }
            },
        );
        if hits.len() > MAX_PLAN {
            return None;
        }
        hits.sort_unstable();
        Some(hits)
    }

    pub fn modified_faces(&self) -> impl Iterator<Item = u32> + '_ {
        self.faces
            .iter()
            .filter_map(|(i, f)| f.is_some().then_some(i))
    }
    pub fn plain_triangles(&self) -> bool {
        matches!(&self.base.source, Source::Triangles(m) if m.face_groups.is_empty()&&m.face_materials.is_empty()&&m.face_provenance.is_empty())
    }
    /// One representative, only when all unchanged faces share the same
    /// metadata. An empty base is handled by checking just the overlay.
    pub fn plain_face_sample(&self) -> Option<u32> {
        (0..self.base.face_count() as u32).find(|&i| self.faces.get(i).is_none())
    }
    /// Avoid scanning a large host mesh when selecting an entire small island.
    /// A capped walk is only a plan. Larger components use the regular index.
    pub fn small_island(&self, seed: u32, limit: usize) -> Option<Vec<u32>> {
        self.point(seed)?;
        let mut seen = BTreeSet::from([seed]);
        let mut pending = vec![seed];
        while let Some(v) = pending.pop() {
            let connected = self
                .incident_faces(v)
                .iter()
                .flat_map(|&i| self.face_vertices(i).unwrap());
            for &u in connected.chain(self.wires.neighbors(v)) {
                if seen.insert(u) {
                    if seen.len() > limit {
                        return None;
                    }
                    pending.push(u);
                }
            }
        }
        Some(seen.into_iter().collect())
    }

    pub fn marked_edges(&self) -> Vec<u32> {
        let mut edges = BTreeSet::new();
        if let Some(m) = self.base.polygons() {
            edges.extend(m.uv_seams.iter().copied());
            edges.extend(m.hard_edges.iter().copied());
            edges.extend(m.edge_creases.keys().copied());
        }
        edges.extend(self.flags.keys().copied());
        edges.into_iter().filter_map(|e| self.edge_id(e)).collect()
    }
    pub fn loose_vertices(&self) -> Vec<u32> {
        let mut ids = self.base.incidence().unused.clone();
        ids.extend(
            self.fans
                .iter()
                .filter_map(|(i, v)| v.is_empty().then_some(i)),
        );
        ids.extend(
            self.points
                .iter()
                .filter_map(|(i, v)| v.is_some().then_some(i)),
        );
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|&v| {
            self.point(v).is_some()
                && self.incident_faces(v).is_empty()
                && self.wires.neighbors(v).is_empty()
        });
        ids
    }
}
