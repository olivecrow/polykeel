//! Conservative surface voxelization and seed-connected probe placement.
use super::*;
mod discover;
pub(super) use discover::discover;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct AutoPoints {
    seeds: Vec<DVec3>,
    #[serde(default)]
    divisions: Option<usize>,
    #[serde(default)]
    voxel_m: Option<f64>,
    #[serde(default)]
    spacing_m: Option<f64>,
    #[serde(default = "default_limit")]
    limit: usize,
}
fn default_limit() -> usize {
    28
}

impl AutoPoints {
    pub(super) fn validate(&self, manual: usize) -> Result<()> {
        if self.seeds.is_empty()
            || self.seeds.len() > self.limit
            || self.seeds.iter().any(|p| !p.is_finite())
            || self.limit > 128 - manual
        {
            return Err(invalid(
                "auto_points requires 1..limit finite seeds, manual points plus limit <= 128",
            ));
        }
        if self.divisions.is_some() && self.voxel_m.is_some()
            || self.divisions.is_some_and(|v| !(8..=128).contains(&v))
            || [self.voxel_m, self.spacing_m]
                .into_iter()
                .flatten()
                .any(|s| !s.is_finite() || s <= 0.)
        {
            return Err(invalid(
                "auto_points requires divisions 8..128 or positive voxel_m, and positive spacing_m",
            ));
        }
        Ok(())
    }

    pub(super) fn generate(&self, f: &Facts, bounds: Aabb3) -> Result<(Vec<DVec3>, Value)> {
        let longest = bounds.size().max_element();
        let cell = self
            .voxel_m
            .unwrap_or(longest / self.divisions.unwrap_or(32) as f64);
        let mut grid = Grid::voxelize(f, bounds, cell)?;
        let mut chosen = vec![];
        for (i, &p) in self.seeds.iter().enumerate() {
            if p.cmplt(bounds.min).any() || p.cmpgt(bounds.max).any() {
                return Err(invalid(format!(
                    "auto_points.seeds[{i}] lies outside the asset bounds"
                )));
            }
            let id = grid.index(grid.coords(p));
            if grid.state[id] == WALL {
                return Err(invalid(format!(
                    "auto_points.seeds[{i}] touches geometry in a {cell:.6} m voxel. Move the seed or use a finer grid"
                )));
            }
            if !chosen.contains(&id) {
                chosen.push(id);
            }
        }
        let spacing = self.spacing_m.unwrap_or(longest / 6.);
        Ok(grid.sample(chosen, self.limit, spacing, None))
    }
}

const WALL: u32 = u32::MAX;
const EMPTY: u32 = WALL - 1;

struct Grid {
    dims: [usize; 3],
    origin: DVec3,
    cell: f64,
    state: Vec<u32>,
}

impl Grid {
    fn new(bounds: Aabb3, cell: f64) -> Result<Self> {
        let size = bounds.size();
        let dims = size
            .to_array()
            .map(|v| ((v / cell - 1e-10).ceil() as usize).max(1));
        if !cell.is_finite() || cell <= 0. || dims.iter().any(|&v| v > 128) {
            return Err(invalid(
                "auto_points exceeds 128 cells on an axis. Increase voxel_m",
            ));
        }
        let origin = bounds.min + (size - DVec3::from_array(dims.map(|v| v as f64)) * cell) * 0.5;
        Ok(Self {
            dims,
            cell,
            origin,
            state: vec![EMPTY; dims.iter().product()],
        })
    }
    fn voxelize(f: &Facts, bounds: Aabb3, cell: f64) -> Result<Self> {
        let mut grid = Self::new(bounds, cell)?;
        for id in 0..f.labels.len() {
            grid.block(f.blas.triangle(id));
        }
        Ok(grid)
    }
    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }
    fn coords(&self, p: DVec3) -> [usize; 3] {
        let t = (p - self.origin) / self.cell;
        std::array::from_fn(|a| (t[a] as usize).min(self.dims[a] - 1))
    }
    fn unpack(&self, id: usize) -> [usize; 3] {
        let row = id / self.dims[0];
        [id % self.dims[0], row % self.dims[1], row / self.dims[1]]
    }
    fn center(&self, id: usize) -> DVec3 {
        self.origin + DVec3::from_array(self.unpack(id).map(|v| v as f64 + 0.5)) * self.cell
    }

    /// SAT in voxel coordinates. Bounds handle X/Y/Z. Cache the triangle plane
    /// and the nine edge x axis intervals once per triangle. Touching blocks both cells.
    fn block(&mut self, tri: [DVec3; 3]) {
        const PAD: f64 = 1.0e-8;
        let [a, b, c] = tri.map(|v| (v - self.origin) / self.cell);
        let lo = a.min(b).min(c) - DVec3::splat(PAD);
        let hi = a.max(b).max(c) + DVec3::splat(PAD);
        let range = |i: usize| (lo[i] as usize)..=(hi[i] as usize).min(self.dims[i] - 1);
        let mut tests = [(DVec3::ZERO, 0., 0.); 10];
        let mut n = 0;
        let mut axis = |u: DVec3| {
            if u.length_squared() == 0. {
                return;
            }
            let (x, y, z) = (u.dot(a), u.dot(b), u.dot(c));
            let r = u.abs().element_sum() * (0.5 + PAD);
            tests[n] = (u, x.min(y).min(z) - r, x.max(y).max(z) + r);
            n += 1;
        };
        axis((b - a).cross(c - a));
        for edge in [b - a, c - b, a - c] {
            for v in [DVec3::X, DVec3::Y, DVec3::Z] {
                axis(edge.cross(v));
            }
        }
        for z in range(2) {
            for y in range(1) {
                for x in range(0) {
                    let i = self.index([x, y, z]);
                    if self.state[i] == WALL {
                        continue;
                    }
                    let p = DVec3::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
                    if tests[..n].iter().all(|&(u, min, max)| {
                        let dot = p.dot(u);
                        dot >= min && dot <= max
                    }) {
                        self.state[i] = WALL;
                    }
                }
            }
        }
    }

    fn sample(
        &mut self,
        mut chosen: Vec<usize>,
        limit: usize,
        spacing: f64,
        filter: Option<&mut discover::Filter>,
    ) -> (Vec<DVec3>, Value) {
        let (reached, boundary, capped) = self.spread(&mut chosen, limit, spacing, filter);
        let positions: Vec<_> = chosen.into_iter().map(|i| self.center(i)).collect();
        let stats = json!({"divisions":self.dims,"voxel_m":self.cell,"spacing_m":spacing,"limit":limit,
            "occupied":self.state.iter().filter(|&&v| v==WALL).count(),
            "reachable":reached,"touches_boundary":boundary,"capped":capped,"points":positions});
        (positions, stats)
    }

    fn neighbors(&self, i: usize) -> [Option<usize>; 6] {
        let [x, y, z] = self.unpack(i);
        let [nx, ny, nz] = self.dims;
        [
            (x > 0).then(|| i - 1),
            (x + 1 < nx).then_some(i + 1),
            (y > 0).then(|| i - nx),
            (y + 1 < ny).then_some(i + nx),
            (z > 0).then(|| i - nx * ny),
            (z + 1 < nz).then_some(i + nx * ny),
        ]
    }

    /// Six-connected graph distances keep narrow walls between components.
    /// Incremental multi-source BFS updates only cells improved by each new probe.
    fn spread(
        &mut self,
        chosen: &mut Vec<usize>,
        limit: usize,
        spacing: f64,
        mut filter: Option<&mut discover::Filter>,
    ) -> (usize, bool, bool) {
        let mut queue = chosen.clone();
        let mut reachable = chosen.clone();
        for &i in chosen.iter() {
            self.state[i] = 0;
        }
        let mut boundary = false;
        let mut reached = 0;
        loop {
            let mut next = 0;
            while next < queue.len() {
                let i = queue[next];
                next += 1;
                let d = self.state[i] + 1;
                for neighbor in self.neighbors(i) {
                    let Some(j) = neighbor else {
                        boundary = true;
                        continue;
                    };
                    if self.state[j] != WALL && self.state[j] > d {
                        if self.state[j] == EMPTY {
                            reachable.push(j);
                        }
                        self.state[j] = d;
                        queue.push(j);
                    }
                }
            }
            if reached == 0 {
                reached = reachable.len();
                if let Some(check) = &filter {
                    reachable.retain(|&i| check.eligible(i));
                }
            }
            let far = loop {
                let Some((k, &i)) = reachable
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, id)| self.state[**id])
                else {
                    return (reached, boundary, false);
                };
                if self.state[i] == 0 || (self.state[i] as f64) * self.cell < spacing {
                    return (reached, boundary, false);
                }
                if chosen.len() == limit {
                    return (reached, boundary, true);
                }
                if let Some(check) = &mut filter
                    && !check.accepts(self.center(i))
                {
                    if check.exhausted() {
                        return (reached, boundary, false);
                    }
                    reachable.swap_remove(k);
                    continue;
                }
                break i;
            };
            chosen.push(far);
            self.state[far] = 0;
            queue.clear();
            queue.push(far);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_wall_and_tangent_contact() {
        let mut grid = Grid::new(
            Aabb3 {
                min: DVec3::ZERO,
                max: DVec3::splat(8.),
            },
            1.,
        )
        .unwrap();
        let a = DVec3::X * 4.;
        let b = a + DVec3::Y * 8.;
        let c = a + DVec3::Z * 8.;
        grid.block([a, b, c]);
        grid.block([b, c, b + c - a]);
        let mut chosen = vec![0];
        let (n, touches, capped) = grid.spread(&mut chosen, 8, 1., None);
        assert_eq!((n, touches, capped), (3 * 8 * 8, true, true));
        assert!(chosen.iter().all(|&id| grid.center(id).x < 3.));
        assert_eq!(grid.state.iter().filter(|&&s| s == WALL).count(), 2 * 8 * 8);
    }
    #[test]
    fn sloped_surface_preserves_empty_corners() {
        let mut grid = Grid::new(
            Aabb3 {
                min: DVec3::ZERO,
                max: DVec3::splat(8.),
            },
            1.,
        )
        .unwrap();
        grid.block([DVec3::X * 8., DVec3::Y * 8., DVec3::Z * 8.]);
        assert_eq!(grid.state[0], EMPTY);
        assert_eq!(grid.state[grid.index([3, 3, 2])], WALL);
        assert_eq!(grid.state[grid.index([7, 7, 7])], EMPTY);
    }
}
