//! External surface cameras and targeted perspective orbits, in asset metres.
use super::*;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub(super) enum Projection {
    #[default]
    Orthographic,
    Perspective,
    Both,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Orbit {
    target: DVec3,
    distance_m: f64,
    angles: Vec<[f64; 2]>,
}

impl Orbit {
    pub(super) fn validate(&self) -> Result<usize> {
        if !self.target.is_finite()
            || !self.distance_m.is_finite()
            || self.distance_m <= 0.
            || self.angles.is_empty()
            || self.angles.iter().any(|[yaw, pitch]| {
                !(-360. ..=360.).contains(yaw) || !(-90. ..=90.).contains(pitch)
            })
        {
            return Err(invalid(
                "orbits need a finite target, positive distance_m and [yaw,pitch] in -360..360, -90..90 degrees",
            ));
        }
        Ok(self.angles.len())
    }

    pub(super) fn append(
        &self,
        pass: &mut VisibilityPass,
        fov: f64,
        eyes: &mut Vec<DVec3>,
    ) -> Result<()> {
        for &[yaw, pitch] in &self.angles {
            let (x, z) = yaw.to_radians().sin_cos();
            let (y, h) = pitch.to_radians().sin_cos();
            let dir = DVec3::new(x * h, y, z * h);
            let eye = self.target + dir * self.distance_m;
            if self.distance_m <= pass.radius_m() * 1e-6 {
                return Err(invalid("orbit distance lies inside the camera near plane"));
            }
            pass.camera(eye, -dir, fov, ORBIT)?;
            eyes.push(eye);
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Tiles {
    divisions: Option<u32>,
    size_m: Option<f64>,
    offset_m: Option<f64>,
    edges: bool,
    pub(super) resolution: Option<u32>,
    pub(super) refine: usize,
}

impl Default for Tiles {
    fn default() -> Self {
        Self {
            divisions: None,
            size_m: None,
            offset_m: None,
            edges: true,
            resolution: None,
            refine: 0,
        }
    }
}

impl Tiles {
    pub(super) fn validate(&self) -> Result<()> {
        if self.divisions.is_some() && self.size_m.is_some()
            || self.divisions.is_some_and(|n| !(1..=12).contains(&n))
            || [self.size_m, self.offset_m]
                .into_iter()
                .flatten()
                .any(|s| !s.is_finite() || s <= 0.)
            || self.resolution.is_some_and(|n| !(32..=2048).contains(&n))
            || self.refine > 48
        {
            return Err(invalid(
                "tiles require divisions 1..12 or positive size_m, positive offset_m, resolution 32..2048 and refine 0..48",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Tile {
    center: DVec3,
    normal: DVec3,
    u: DVec3,
    v: DVec3,
}

pub(super) struct Surface {
    tiles: Vec<Tile>,
    bounds: Aabb3,
    dims: [usize; 3],
    step: DVec3,
    offset: f64,
    edge_views: usize,
}

fn axis(a: usize) -> DVec3 {
    [DVec3::X, DVec3::Y, DVec3::Z][a]
}

impl Surface {
    pub(super) fn append(
        t: &Tiles,
        bounds: Aabb3,
        pass: &mut VisibilityPass,
        fov: f64,
    ) -> Result<Self> {
        let size = bounds.size();
        let longest = size.max_element();
        let width = t
            .size_m
            .unwrap_or(longest / t.divisions.unwrap_or(4) as f64);
        // Frame at least 115% of the span on the box. A closer explicit offset
        // requires finer cells to avoid blind strips between adjacent cameras.
        let footprint = 2. * (fov.to_radians() * 0.5).tan() / 1.15;
        let width = width.min(t.offset_m.unwrap_or(f64::INFINITY) * footprint);
        let dims = size
            .to_array()
            .map(|x| ((x / width - 1e-10).ceil() as usize).max(1));
        if dims.iter().any(|&n| n > 12) {
            return Err(invalid(
                "tiles would exceed 12 divisions on an axis. Increase size_m, offset_m or fov_degrees",
            ));
        }
        let step = size / DVec3::from_array(dims.map(|v| v as f64));
        let offset = t.offset_m.unwrap_or(step.max_element() / footprint);
        let mut tiles = Vec::new();
        for a in 0..3 {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            if step[b] == 0. || step[c] == 0. {
                continue;
            }
            let u = axis(b) * step[b];
            let v = axis(c) * step[c];
            for sign in [-1., 1.] {
                let normal = axis(a) * sign;
                let start = bounds.min + axis(a) * if sign > 0. { size[a] } else { 0. };
                for i in 0..dims[b] {
                    for j in 0..dims[c] {
                        let center = start + u * (i as f64 + 0.5) + v * (j as f64 + 0.5);
                        pass.camera(center + normal * offset, -normal, fov, TILE)?;
                        tiles.push(Tile {
                            center,
                            normal,
                            u,
                            v,
                        });
                    }
                }
            }
        }
        let first = pass.view_count();
        if t.edges {
            // Bisector views cover the 12 edges and the eight corner octants.
            let mid = (bounds.min + bounds.max) * 0.5;
            for a in 0..3 {
                if step[a] == 0. {
                    continue;
                }
                for b in [-1., 1.] {
                    for c in [-1., 1.] {
                        let side = axis((a + 1) % 3) * b + axis((a + 2) % 3) * c;
                        let dir = side.normalize();
                        let start = mid + side * size * 0.5 - axis(a) * size[a] * 0.5;
                        for i in 0..dims[a] {
                            let target = start + axis(a) * step[a] * (i as f64 + 0.5);
                            pass.camera(target + dir * offset, -dir, fov, TILE)?;
                        }
                    }
                }
            }
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    for z in [-1., 1.] {
                        let side = DVec3::new(x, y, z);
                        let dir = side.normalize();
                        let target = mid + side * size * 0.5;
                        pass.camera(target + dir * offset, -dir, fov, TILE)?;
                    }
                }
            }
        }
        Ok(Self {
            tiles,
            bounds,
            dims,
            step,
            offset,
            edge_views: pass.view_count() - first,
        })
    }

    pub(super) fn stats(&self) -> Value {
        json!({"divisions":self.dims, "cell_m":self.step,"offset_m":self.offset,
            "face_views":self.tiles.len(),"edge_corner_views":self.edge_views})
    }

    /// One bounded quadtree step. Rank by unresolved thin faces in the
    /// matching normal hemisphere. Preserve the original views in the union.
    pub(super) fn refine(
        &self,
        f: &Facts,
        seen: &[u8],
        limit: usize,
        pass: &mut VisibilityPass,
        fov: f64,
    ) -> Result<()> {
        let mut scores = vec![0usize; self.tiles.len()];
        let mut starts = [[0; 2]; 3];
        let mut first = 0;
        for (a, pair) in starts.iter_mut().enumerate() {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            if self.step[b] == 0. || self.step[c] == 0. {
                continue;
            }
            for start in pair {
                *start = first;
                first += self.dims[b] * self.dims[c];
            }
        }
        for (id, &bits) in seen.iter().enumerate() {
            if bits != 0 {
                continue;
            }
            let tri = f.blas.triangle(id);
            if !detail::thin(tri, pass) {
                continue;
            }
            let n = spatial::triangle_normal(tri);
            let a = if n.x.abs() >= n.y.abs().max(n.z.abs()) {
                0
            } else if n.y.abs() >= n.z.abs() {
                1
            } else {
                2
            };
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            if self.step[b] == 0. || self.step[c] == 0. {
                continue;
            }
            let p = lint::center(tri) - self.bounds.min;
            let index =
                |axis: usize| ((p[axis] / self.step[axis]) as usize).min(self.dims[axis] - 1);
            scores[starts[a][usize::from(n[a] > 0.)] + index(b) * self.dims[c] + index(c)] += 1;
        }
        let mut order: Vec<_> = scores.iter().enumerate().filter(|(_, s)| **s > 0).collect();
        order.sort_by_key(|&(i, &n)| (std::cmp::Reverse(n), i));
        for (id, _) in order.into_iter().take(limit) {
            let Tile {
                center,
                normal,
                u,
                v,
            } = self.tiles[id];
            for i in [-0.25, 0.25] {
                for j in [-0.25, 0.25] {
                    pass.camera(
                        center + u * i + v * j + normal * (self.offset * 0.5),
                        -normal,
                        fov,
                        REFINE,
                    )?;
                }
            }
        }
        Ok(())
    }
}
