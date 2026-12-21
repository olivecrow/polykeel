//! Seedless inspection of substantial empty regions. A grid void may be
//! inside a solid box. Require actual inward-facing first hits as well.
use super::*;

const DIVISIONS: usize = 32;
const MAX_TESTS: usize = 2048;
const MIN_REGION: usize = 8;

pub(in crate::asset::visibility) fn discover(
    f: &Facts,
    bounds: Aabb3,
    precision: Preset,
) -> Result<(Vec<DVec3>, Value)> {
    // Keep the grid and traversal identical. A higher budget extends the same
    // deterministic prefix, even when distinct rooms outnumber the fast budget.
    let width = bounds.size().max_element();
    let mut grid = Grid::voxelize(f, bounds, width / DIVISIONS as f64)?;
    let (limit, spacing) = match precision {
        Preset::Fast => (8, width / 6.),
        Preset::Standard => (28, width / 6.),
        Preset::Precise => (48, width / 9.),
    };
    let mut filter = Filter::new(&grid, &f.blas);
    let mut starts = vec![];
    for region in filter.regions(&grid) {
        if filter.exhausted() {
            break;
        }
        // Limit work inside a single large solid. Spread tests through the
        // top-ranked cells rather than retrying only adjacent positions.
        let n = region.len().min(32);
        for k in 0..n {
            let id = region[k * region.len() / n];
            if filter.accepts(grid.center(id)) {
                starts.push(id);
                break;
            }
        }
    }
    let spaces = starts.len();
    starts.truncate(limit);
    let (positions, mut stats) = grid.sample(starts, limit, spacing, Some(&mut filter));
    stats["spaces"] = json!(spaces);
    stats["search_limited"] = json!(filter.exhausted());
    stats["capped"] = json!(spaces > limit || stats["capped"] == true);
    Ok((positions, stats))
}

// Bits 0..2 and 3..5 are opposite directions on matching axes. A single
// slanted exterior triangle can intersect three rays but never an opposing pair.
fn surrounded(mask: u8) -> bool {
    mask.count_ones() >= 3 && mask & (mask >> 3) != 0
}

pub(super) struct Filter<'a> {
    mesh: &'a MeshBlas,
    rank: Vec<u16>,
    tested: usize,
}

impl<'a> Filter<'a> {
    fn new(grid: &Grid, mesh: &'a MeshBlas) -> Self {
        // Sweep six grid directions. Prefer more surrounding surfaces, then
        // larger clearance. This is just a shortlist, never visibility evidence.
        let n = grid.state.len();
        let mut hits = vec![0u8; n];
        let mut clearance = vec![u16::MAX; n];
        for axis in 0..3 {
            let stride = grid.dims[..axis].iter().product::<usize>();
            let len = grid.dims[axis];
            for start in (0..n).step_by(stride * len) {
                for line in start..start + stride {
                    for reverse in [false, true] {
                        let mut prev = None;
                        for j in 0..len {
                            let id = line + stride * if reverse { len - 1 - j } else { j };
                            if grid.state[id] == WALL {
                                prev = Some(j);
                                continue;
                            }
                            if let Some(wall) = prev {
                                hits[id] |= 1 << (axis + 3 * usize::from(reverse));
                                clearance[id] = clearance[id].min((j - wall) as u16);
                            }
                        }
                    }
                }
            }
        }
        let rank = hits
            .into_iter()
            .zip(clearance)
            .map(|(h, d)| {
                if surrounded(h) {
                    h.count_ones() as u16 * 64 + d
                } else {
                    0
                }
            })
            .collect();
        Self {
            mesh,
            rank,
            tested: 0,
        }
    }

    // One starting position per disconnected region before adding coverage.
    fn regions(&self, grid: &Grid) -> Vec<Vec<usize>> {
        let mut visited = vec![false; grid.state.len()];
        let mut regions = vec![];
        let mut queue = vec![];
        for i in 0..visited.len() {
            if visited[i] || grid.state[i] == WALL {
                continue;
            }
            visited[i] = true;
            queue.clear();
            queue.push(i);
            let mut next = 0;
            while next < queue.len() {
                let id = queue[next];
                next += 1;
                for neighbor in grid.neighbors(id).into_iter().flatten() {
                    if !visited[neighbor] && grid.state[neighbor] != WALL {
                        visited[neighbor] = true;
                        queue.push(neighbor);
                    }
                }
            }
            if queue.len() < MIN_REGION {
                continue;
            }
            let mut candidates: Vec<_> = queue
                .iter()
                .copied()
                .filter(|&id| self.eligible(id))
                .collect();
            if candidates.is_empty() {
                continue;
            }
            candidates.sort_by_key(|&id| std::cmp::Reverse(self.rank[id]));
            regions.push(candidates);
        }
        regions.sort_by_key(|region| std::cmp::Reverse(region.len()));
        regions
    }
    pub(super) fn eligible(&self, i: usize) -> bool {
        self.rank[i] > 0
    }
    pub(super) fn exhausted(&self) -> bool {
        self.tested >= MAX_TESTS
    }
    pub(super) fn accepts(&mut self, point: DVec3) -> bool {
        if self.exhausted() {
            return false;
        }
        self.tested += 1;
        let mut visible = 0;
        for (k, axis) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
            for (side, dir) in [axis, -axis].into_iter().enumerate() {
                if let Some(hit) = self.mesh.raycast(point, dir, f64::INFINITY) {
                    if hit.normal.dot(dir) >= -1e-8 {
                        return false;
                    }
                    visible |= 1 << (k + side * 3);
                }
            }
        }
        surrounded(visible)
    }
}
