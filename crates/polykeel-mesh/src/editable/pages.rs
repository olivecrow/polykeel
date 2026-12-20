use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

// Chunks match the standard 32K-triangle buffer. Share untouched 32-record
// ranges within a dirty chunk as well (including for back-to-back appends).
const CHUNK: u32 = 32 * 1024;
const RANGE: u32 = 32;
/// Cache conservative summaries beside the records they describe. Copying
/// a mesh shares them. A write invalidates just its own page and chunk.
#[derive(Clone, Debug)]
struct Group<T, B> {
    entries: BTreeMap<u32, T>,
    summary: OnceLock<Option<B>>,
}

impl<T, B> Default for Group<T, B> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            summary: OnceLock::new(),
        }
    }
}

type Chunk<T, B> = Group<Arc<Group<T, B>>, B>;
#[derive(Clone, Debug)]
pub(super) struct Pages<T, B = ()> {
    chunks: BTreeMap<u32, Arc<Chunk<T, B>>>,
    len: usize,
}

impl<T, B> Default for Pages<T, B> {
    fn default() -> Self {
        Self {
            chunks: BTreeMap::new(),
            len: 0,
        }
    }
}

impl<T: Clone, B: Copy> Pages<T, B> {
    pub fn get(&self, i: u32) -> Option<&T> {
        self.chunks
            .get(&(i / CHUNK))?
            .entries
            .get(&(i / RANGE))?
            .entries
            .get(&i)
    }
    pub fn insert(&mut self, i: u32, value: T) {
        let chunk = Arc::make_mut(self.chunks.entry(i / CHUNK).or_default());
        chunk.summary.take();
        let page = Arc::make_mut(chunk.entries.entry(i / RANGE).or_default());
        page.summary.take();
        self.len += usize::from(page.entries.insert(i, value).is_none());
    }
    pub fn remove(&mut self, i: u32) {
        if self.get(i).is_none() {
            return;
        }
        let chunk = Arc::make_mut(self.chunks.get_mut(&(i / CHUNK)).unwrap());
        chunk.summary.take();
        let page = Arc::make_mut(chunk.entries.get_mut(&(i / RANGE)).unwrap());
        page.summary.take();
        page.entries.remove(&i);
        self.len -= 1;
        if page.entries.is_empty() {
            chunk.entries.remove(&(i / RANGE));
        }
        if chunk.entries.is_empty() {
            self.chunks.remove(&(i / CHUNK));
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.chunks
            .values()
            .flat_map(|c| c.entries.values())
            .flat_map(|p| p.entries.iter().map(|(&i, v)| (i, v)))
    }
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn visit(
        &self,
        summarize: impl Fn(&T) -> Option<B>,
        union: impl Fn(B, B) -> B,
        accept: impl Fn(&B) -> bool,
        mut visit: impl FnMut(u32, &T),
    ) {
        let page_bounds = |page: &Arc<Group<T, B>>| {
            *page
                .summary
                .get_or_init(|| page.entries.values().filter_map(&summarize).reduce(&union))
        };
        for chunk in self.chunks.values() {
            let bounds = chunk.summary.get_or_init(|| {
                chunk
                    .entries
                    .values()
                    .filter_map(&page_bounds)
                    .reduce(&union)
            });
            if !bounds.as_ref().is_some_and(&accept) {
                continue;
            }
            for page in chunk.entries.values() {
                if page_bounds(page).as_ref().is_some_and(&accept) {
                    for (&i, item) in &page.entries {
                        visit(i, item);
                    }
                }
            }
        }
    }

    pub fn changed_since(&self, before: &Self) -> Vec<u32>
    where
        T: PartialEq,
    {
        let mut ids = vec![];
        for (i, chunk) in &self.chunks {
            let previous = before.chunks.get(i);
            if previous.is_some_and(|prev| Arc::ptr_eq(prev, chunk)) {
                continue;
            }
            for (j, page) in chunk.entries.iter() {
                if previous
                    .and_then(|c| c.entries.get(j))
                    .is_some_and(|prev| Arc::ptr_eq(prev, page))
                {
                    continue;
                }
                ids.extend(
                    page.entries
                        .iter()
                        .filter_map(|(&k, v)| (before.get(k) != Some(v)).then_some(k)),
                );
            }
        }
        ids
    }
}
