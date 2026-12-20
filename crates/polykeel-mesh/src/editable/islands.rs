//! Connected components by shared vertex, including loose edges.
//! A transaction can keep old labels if every lost connection has a path
//! in the new local neighbourhood. A failed proof is never assumed to be a
//! split. Try the immutable source, then recompute exactly if necessary.
use super::*;

#[derive(Debug)]
pub(super) struct Components {
    labels: Vec<u32>,
    // Consecutive IDs often come from one submesh. Store (root, start, end)
    // sorted by root to find a small island without walking the whole model.
    runs: Option<Vec<(u32, u32, u32)>>,
}

impl Components {
    fn root(&mut self, mut a: u32) -> u32 {
        while a != self.labels[a as usize] {
            let b = self.labels[a as usize];
            self.labels[a as usize] = self.labels[b as usize];
            a = self.labels[a as usize];
        }
        a
    }
    fn join(&mut self, a: u32, b: u32) {
        let (x, y) = edge_key(self.root(a), self.root(b));
        self.labels[y as usize] = x;
    }
    fn build<'a>(
        n: u32,
        faces: impl Iterator<Item = &'a [u32]>,
        wires: impl Iterator<Item = Edge>,
    ) -> Arc<Self> {
        let mut islands = Self {
            labels: (0..n).collect(),
            runs: None,
        };
        for ids in faces {
            for &b in &ids[1..] {
                islands.join(ids[0], b);
            }
        }
        for (a, b) in wires {
            islands.join(a, b);
        }
        for i in 0..n {
            islands.labels[i as usize] = islands.root(i);
        }
        // Limit the extra index to 3 MiB even on fully interleaved input.
        let mut runs = Vec::new();
        let mut start = 0;
        for group in islands.labels.chunk_by(|a, b| a == b) {
            if runs.len() == 262_144 {
                return Arc::new(islands);
            }
            let end = start + group.len() as u32;
            runs.push((group[0], start, end));
            start = end;
        }
        runs.sort_unstable();
        islands.runs = Some(runs);
        Arc::new(islands)
    }
}

/// A small proof graph. Deleted vertices can still join *requirements*, but
/// must never appear on a path offered as evidence of current connectivity.
#[derive(Default)]
struct LocalGraph(BTreeMap<u32, u32>);
impl LocalGraph {
    fn root(&self, mut a: u32) -> u32 {
        while let Some(&parent) = self.0.get(&a) {
            if parent == a {
                break;
            }
            a = parent;
        }
        a
    }
    fn join(&mut self, ids: &[u32]) {
        let mut a = self.root(ids[0]);
        for &v in &ids[1..] {
            let (lo, hi) = edge_key(a, self.root(v));
            self.0.insert(hi, lo);
            a = lo;
        }
        self.0.entry(a).or_insert(a);
    }
    fn preserved(&self, m: &EditableMesh<'_>) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let mut proof = Self::default();
        for &v in self.0.keys() {
            for &f in m.incident_faces(v) {
                proof.join(m.face_vertices(f).unwrap());
            }
        }
        for &a in self.0.keys() {
            for &b in m.wires.neighbors(a) {
                proof.join(&[a, b]);
            }
        }
        let mut matches = BTreeMap::new();
        for &v in self.0.keys().filter(|&&v| m.point(v).is_some()) {
            let root = proof.root(v);
            if matches
                .insert(self.root(v), root)
                .is_some_and(|old| old != root)
            {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub(super) struct Islands {
    dense: Arc<Components>,
    redirects: Pages<u32>,
}
impl Islands {
    pub(super) fn root(&self, v: u32) -> u32 {
        let mut a = self.dense.labels.get(v as usize).copied().unwrap_or(v);
        while let Some(&b) = self.redirects.get(a) {
            a = b;
        }
        a
    }
    fn join(&mut self, ids: &[u32]) {
        let mut a = self.root(ids[0]);
        for &b in &ids[1..] {
            let (lo, hi) = edge_key(a, self.root(b));
            if lo != hi {
                self.redirects.insert(hi, lo);
            }
            a = lo;
        }
    }
    fn update(
        mut self,
        m: &EditableMesh<'_>,
        old: Option<&EditableMesh<'_>>,
        changed: impl Iterator<Item = u32>,
    ) -> Option<Self> {
        let mut lost = LocalGraph::default();
        for f in changed {
            let now = m.face_vertices(f).unwrap_or_default();
            let before = match old {
                Some(prev) => prev.face_vertices(f),
                None => ((f as usize) < m.base.face_count()).then(|| m.base.vertices(f)),
            };
            if let Some(ids) = before
                && !ids.iter().all(|v| now.contains(v))
            {
                lost.join(ids);
            }
            if !now.is_empty() {
                self.join(now);
            }
        }
        let wires = old.map_or(&m.base.wires, |prev| &prev.wires);
        for (a, b) in wires.difference(&m.wires) {
            lost.join(&[a, b]);
        }
        for (a, b) in m.wires.difference(wires) {
            self.join(&[a, b]);
        }
        // Deleting a temporary loose triangle or wire can undo a merge.
        // When every lost endpoint is now isolated and owns its dense label,
        // no surviving link can reach this group. Discard just its redirects.
        // Real splits of the base must still fall through to the proof below.
        if !lost.0.is_empty()
            && lost.0.keys().all(|&v| {
                self.dense
                    .labels
                    .get(v as usize)
                    .is_none_or(|&root| root == v)
                    && m.incident_faces(v).is_empty()
                    && m.wires.neighbors(v).is_empty()
            })
        {
            for &v in lost.0.keys() {
                self.redirects.remove(v);
            }
            return Some(self);
        }
        lost.preserved(m).then_some(self)
    }
    pub(super) fn new(m: &EditableMesh<'_>) -> Self {
        let base = &m.base;
        let dense = base.components.get_or_init(|| {
            Components::build(
                base.positions().len() as u32,
                (0..base.face_count() as u32).map(|i| base.vertices(i)),
                base.wires.iter(),
            )
        });
        let initial = Self {
            dense: dense.clone(),
            redirects: Pages::default(),
        };
        initial
            .update(m, None, m.faces.iter().map(|(i, _)| i))
            .unwrap_or_else(|| Self {
                dense: Components::build(
                    m.next_vertex,
                    m.face_ids().filter_map(|i| m.face_vertices(i)),
                    m.wires.iter(),
                ),
                redirects: Pages::default(),
            })
    }
}

impl EditableMesh<'_> {
    /// Return all live vertices or decline the plan. Redirected roots can
    /// include both joined base components and newly inserted vertices.
    pub fn indexed_island(&self, seed: u32, limit: usize) -> Option<Vec<u32>> {
        self.point(seed)?;
        let index = self.islands.get_or_init(|| Islands::new(self));
        let runs = index.dense.runs.as_ref()?;
        if index.redirects.len() > 4096 {
            return None;
        }
        let target = index.root(seed);
        let joined = index
            .redirects
            .iter()
            .filter_map(|(id, _)| (index.root(id) == target).then_some(id));
        let mut ids = Vec::new();
        for root in std::iter::once(target).chain(joined) {
            if root as usize >= index.dense.labels.len() {
                ids.push(root);
                continue;
            }
            let first = runs.partition_point(|r| r.0 < root);
            for &(_, start, end) in runs[first..].iter().take_while(|r| r.0 == root) {
                if ids.len() + (end - start) as usize > limit {
                    return None;
                }
                ids.extend(start..end);
            }
        }
        if ids.len() > limit {
            return None;
        }
        ids.retain(|&v| self.point(v).is_some());
        ids.sort_unstable();
        Some(ids)
    }

    pub(super) fn inherit_islands(&mut self, previous: &Self, dirty: &[u32]) {
        if self.islands.get().is_some() {
            return;
        }
        if let Some(cached) = previous.islands.get()
            && let Some(updated) =
                cached
                    .clone()
                    .update(self, Some(previous), dirty.iter().copied())
        {
            self.islands = Arc::new(OnceLock::from(updated));
        }
    }
}
