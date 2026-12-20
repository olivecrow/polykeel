use super::*;

/// Loose edges have no incident face. Keep both endpoints paged so deleting
/// a vertex or cloning a transaction does not scan/copy the entire wire set.
#[derive(Default, Clone, Debug)]
pub struct WireEdges {
    links: Pages<Vec<u32>>,
    count: usize,
}
impl WireEdges {
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn neighbors(&self, v: u32) -> &[u32] {
        self.links.get(v).map_or(&[], Vec::as_slice)
    }
    pub fn contains(&self, &(a, b): &Edge) -> bool {
        self.neighbors(a).binary_search(&b).is_ok()
    }
    pub fn iter(&self) -> impl Iterator<Item = Edge> + '_ {
        self.links.iter().flat_map(|(a, ends)| {
            ends.iter()
                .copied()
                .filter(move |&b| b > a)
                .map(move |b| (a, b))
        })
    }
    pub(super) fn insert(&mut self, (a, b): Edge) {
        if self.contains(&(a, b)) {
            return;
        }
        for (u, v) in [(a, b), (b, a)] {
            let mut neighbors = self.neighbors(u).to_vec();
            let i = neighbors.binary_search(&v).unwrap_err();
            neighbors.insert(i, v);
            self.links.insert(u, neighbors);
        }
        self.count += 1;
    }
    pub(super) fn remove(&mut self, &(a, b): &Edge) {
        if !self.contains(&(a, b)) {
            return;
        }
        for (u, v) in [(a, b), (b, a)] {
            let mut neighbors = self.neighbors(u).to_vec();
            neighbors.remove(neighbors.binary_search(&v).unwrap());
            self.links.insert(u, neighbors);
        }
        self.count -= 1;
    }
    pub(super) fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = Edge> + 'a {
        self.links
            .changed_since(&other.links)
            .into_iter()
            .flat_map(move |a| {
                self.neighbors(a)
                    .iter()
                    .copied()
                    .filter(move |&b| b > a && !other.contains(&(a, b)))
                    .map(move |b| (a, b))
            })
    }
}
impl FromIterator<Edge> for WireEdges {
    fn from_iter<T: IntoIterator<Item = Edge>>(edges: T) -> Self {
        let mut result = Self::default();
        for e in edges {
            result.insert(e);
        }
        result
    }
}
