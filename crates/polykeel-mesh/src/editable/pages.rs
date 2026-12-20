use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

// Chunks match the standard 32K-triangle buffer. Share untouched 32-record
// ranges within a dirty chunk as well (including for back-to-back appends).
const CHUNK: u32 = 32 * 1024;
const RANGE: u32 = u32::BITS;
// Cache conservative summaries beside the records they describe. Copying
// a mesh shares them. A write invalidates just its own page and chunk.
// A page needs at most 32 ordered values. One presence mask is enough
// to look up a slot without allocating a tree node per handful of edits.
// Tombstones are values too, distinct from an untouched base record.
#[derive(Clone, Debug)]
struct Page<T, B> {
    present: u32,
    values: Vec<T>,
    summary: OnceLock<Option<B>>,
}
impl<T, B> Default for Page<T, B> {
    fn default() -> Self {
        Self {
            present: 0,
            values: Vec::new(),
            summary: OnceLock::new(),
        }
    }
}
impl<T, B> Page<T, B> {
    fn bit(i: u32) -> u32 {
        1 << (i % RANGE)
    }
    fn rank(&self, bit: u32) -> usize {
        (self.present & (bit - 1)).count_ones() as usize
    }
    fn get(&self, i: u32) -> Option<&T> {
        let bit = Self::bit(i);
        (self.present & bit != 0).then(|| &self.values[self.rank(bit)])
    }
    fn iter(&self, page: u32) -> impl Iterator<Item = (u32, &T)> {
        let mut bits = self.present;
        self.values.iter().map(move |v| {
            let key = page * RANGE + bits.trailing_zeros();
            bits &= bits - 1;
            (key, v)
        })
    }
}

#[derive(Clone, Debug)]
struct Chunk<T, B> {
    entries: BTreeMap<u32, Arc<Page<T, B>>>,
    summary: OnceLock<Option<B>>,
}

impl<T, B> Default for Chunk<T, B> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            summary: OnceLock::new(),
        }
    }
}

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
    #[inline]
    pub fn get(&self, i: u32) -> Option<&T> {
        self.chunks
            .get(&(i / CHUNK))?
            .entries
            .get(&(i / RANGE))?
            .get(i)
    }
    fn writable(&mut self, i: u32) -> (&mut Page<T, B>, &mut usize) {
        let chunk = Arc::make_mut(self.chunks.entry(i / CHUNK).or_default());
        chunk.summary.take();
        let page = Arc::make_mut(chunk.entries.entry(i / RANGE).or_default());
        page.summary.take();
        (page, &mut self.len)
    }
    pub fn insert(&mut self, i: u32, value: T) {
        let (page, len) = self.writable(i);
        let bit = Page::<T, B>::bit(i);
        let slot = page.rank(bit);
        if page.present & bit != 0 {
            page.values[slot] = value;
        } else {
            page.values.insert(slot, value);
            page.present |= bit;
            *len += 1;
        }
    }
    pub fn get_or_insert_with(&mut self, i: u32, init: impl FnOnce() -> T) -> &mut T {
        let (page, len) = self.writable(i);
        let bit = Page::<T, B>::bit(i);
        let slot = page.rank(bit);
        if page.present & bit == 0 {
            page.values.insert(slot, init());
            page.present |= bit;
            *len += 1;
        }
        &mut page.values[slot]
    }
    pub fn remove(&mut self, i: u32) {
        let Some(chunk) = self.chunks.get_mut(&(i / CHUNK)) else {
            return;
        };
        let chunk = Arc::make_mut(chunk);
        let Some(page) = chunk.entries.get_mut(&(i / RANGE)) else {
            return;
        };
        let bit = Page::<T, B>::bit(i);
        if page.present & bit == 0 {
            return;
        }
        let page = Arc::make_mut(page);
        chunk.summary.take();
        page.summary.take();
        page.values.remove(page.rank(bit));
        page.present &= !bit;
        self.len -= 1;
        if page.present == 0 {
            chunk.entries.remove(&(i / RANGE));
        }
        if chunk.entries.is_empty() {
            self.chunks.remove(&(i / CHUNK));
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.chunks
            .values()
            .flat_map(|c| c.entries.iter())
            .flat_map(|(&key, p)| p.iter(key))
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
        let page_bounds = |page: &Arc<Page<T, B>>| {
            *page
                .summary
                .get_or_init(|| page.values.iter().filter_map(&summarize).reduce(&union))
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
            for (&key, page) in &chunk.entries {
                if page_bounds(page).as_ref().is_some_and(&accept) {
                    for (i, item) in page.iter(key) {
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
                    page.iter(*j)
                        .filter_map(|(k, v)| (before.get(k) != Some(v)).then_some(k)),
                );
            }
        }
        ids
    }
}
