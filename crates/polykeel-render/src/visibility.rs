//! Per-source-triangle visibility. IDs are independent of slots and draw order.
//! The depth-winning IDs for different camera groups are accumulated independently.
mod cpu;
mod gpu;

use crate::{HeadlessRenderer, Result, failed};
use glam::{DMat4, DVec3};

/// Normalized mesh and the exact same view matrices for both backends.
pub struct VisibilityPass {
    vertices: std::sync::Arc<Vec<[f32; 3]>>,
    views: Vec<[[f32; 4]; 4]>,
    masks: Vec<u8>,
    center: DVec3,
    radius: f64,
    pub exterior_views: usize,
    pub resolution: u32,
    two_sided: bool,
}

pub struct Seen {
    pub flags: Vec<u8>,
    pub backend: String,
    pub adapter: String,
}

impl VisibilityPass {
    /// The caller supplies world triangles in source order, including handedness corrections.
    pub fn new(
        triangles: impl ExactSizeIterator<Item = [DVec3; 3]> + Clone,
        grid: u32,
        resolution: u32,
        points: &[DVec3],
        two_sided: bool,
    ) -> Result<Self> {
        if grid > 4 || (grid == 0 && points.is_empty()) {
            return Err(failed("invalid exterior grid or empty view set"));
        }
        let mut pass = Self::prepare(triangles, resolution, two_sided)?;
        if grid != 0 {
            pass.sphere(grid, None, 1)?;
        }
        pass.probes(points, 2)?;
        Ok(pass)
    }

    /// Upload the same source ordering for every camera group.
    pub fn prepare(
        triangles: impl ExactSizeIterator<Item = [DVec3; 3]> + Clone,
        resolution: u32,
        two_sided: bool,
    ) -> Result<Self> {
        if !(32..=2048).contains(&resolution)
            || triangles.len() == 0
            || triangles.len() > u32::MAX as usize / 3
        {
            return Err(failed("invalid visibility dimensions or empty input"));
        }
        // Subtract the origin before casting to f32. Far-from-origin placements
        // otherwise lose small triangles on the device.
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = -lo;
        for v in triangles.clone().flatten() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let center = (lo + hi) * 0.5;
        let radius = (hi - lo).length() * 0.5;
        if !radius.is_finite() || radius <= 0.0 || !center.is_finite() {
            return Err(failed("visibility requires nonzero finite bounds"));
        }
        let local = |v: DVec3| (v - center) / radius;
        let mut vertices = Vec::with_capacity(triangles.len() * 3);
        vertices.extend(triangles.flatten().map(|v| local(v).as_vec3().to_array()));
        Ok(Self {
            vertices: vertices.into(),
            center,
            radius,
            views: vec![],
            masks: vec![],
            exterior_views: 0,
            resolution,
            two_sided,
        })
    }

    pub fn empty_views(&self) -> Self {
        Self {
            vertices: self.vertices.clone(),
            views: vec![],
            masks: vec![],
            center: self.center,
            radius: self.radius,
            exterior_views: 0,
            resolution: self.resolution,
            two_sided: self.two_sided,
        }
    }

    pub fn radius_m(&self) -> f64 {
        self.radius
    }

    pub fn view_count(&self) -> usize {
        self.views.len()
    }

    fn push(&mut self, eye: DVec3, forward: DVec3, proj: DMat4, bit: u8) -> Result<()> {
        if !bit.is_power_of_two()
            || !eye.is_finite()
            || eye.abs().max_element() > 1e4
            || !forward.is_normalized()
            || !proj.is_finite()
        {
            return Err(failed(
                "invalid visibility camera or position too far from asset bounds",
            ));
        }
        let up = if forward.y.abs() > 0.99 {
            DVec3::Z
        } else {
            DVec3::Y
        };
        let view = DMat4::look_to_rh(eye, forward, up);
        self.views.push((proj * view).as_mat4().to_cols_array_2d());
        self.masks.push(bit);
        Ok(())
    }

    /// Without a FOV keep the original orthographic framing exactly. Circumscribe the
    /// normalized sphere for perspective instead of just fitting its central plane.
    pub fn sphere(&mut self, grid: u32, fov_degrees: Option<f64>, bit: u8) -> Result<()> {
        if !(1..=4).contains(&grid) {
            return Err(failed("invalid sphere grid"));
        }
        let (proj, distance) = if let Some(deg) = fov_degrees {
            (perspective(deg)?, 1.01 / (deg.to_radians() * 0.5).sin())
        } else {
            (DMat4::orthographic_rh(-1.01, 1.01, -1.01, 1.01, 4., 0.), 2.)
        };
        // Nested cube shell, 24*g² + 2 unique directions. Map to a sphere
        // with reduced density variation at cube corners. Reverse Z throughout.
        let g = grid as i32;

        for x in -g..=g {
            for y in -g..=g {
                for z in -g..=g {
                    if x.abs().max(y.abs()).max(z.abs()) != g {
                        continue;
                    }
                    let v = DVec3::new(x as f64, y as f64, z as f64) / g as f64;
                    let [a, b, c] = (v * v).to_array();
                    let s = |a: f64, b: f64| (1. - (a + b) * 0.5 + a * b / 3.).sqrt();
                    let dir = (v * DVec3::new(s(b, c), s(c, a), s(a, b))).normalize();
                    self.push(dir * distance, -dir, proj, bit)?;
                }
            }
        }
        self.exterior_views += (24 * grid * grid + 2) as usize;
        Ok(())
    }

    /// Perspective eye and direction in the same world coordinates as the triangles.
    pub fn camera(&mut self, eye: DVec3, forward: DVec3, degrees: f64, bit: u8) -> Result<()> {
        self.push(
            (eye - self.center) / self.radius,
            forward,
            perspective(degrees)?,
            bit,
        )
    }

    pub fn probes(&mut self, points: &[DVec3], bit: u8) -> Result<()> {
        if points.len() > 128 {
            return Err(failed("too many probes"));
        }
        // A one-pixel overlap on each cube edge avoids missing a seam.
        let fov = 2.0 * (1. + 2. / self.resolution as f64).atan();
        let perspective = DMat4::perspective_infinite_reverse_rh(fov, 1., 1e-6);
        for &p in points {
            let eye = (p - self.center) / self.radius;
            for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
                for f in [axis, -axis] {
                    self.push(eye, f, perspective, bit)?;
                }
            }
        }
        Ok(())
    }

    pub fn cpu(&self) -> Seen {
        cpu::run(self)
    }
    pub fn gpu(&self, renderer: &HeadlessRenderer) -> Result<Seen> {
        gpu::run(self, renderer)
    }
}

fn perspective(degrees: f64) -> Result<DMat4> {
    if !(15.0..=120.0).contains(&degrees) {
        return Err(failed("invalid FOV"));
    }
    Ok(DMat4::perspective_infinite_reverse_rh(
        degrees.to_radians(),
        1.,
        1e-6,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> VisibilityPass {
        let tri = [-DVec3::X - DVec3::Y, DVec3::X - DVec3::Y, DVec3::Y];
        VisibilityPass::new(
            [tri, tri.map(|p| p * 0.5 - DVec3::Z * 0.1)].into_iter(),
            1,
            64,
            &[DVec3::Z * 0.5],
            false,
        )
        .unwrap()
    }
    #[test]
    fn probes_have_separate_ids_and_respect_depth() {
        let p = sample();
        assert_eq!(p.views.len(), 32);
        let seen = p.cpu();
        assert_eq!(seen.flags[0], 3);
        assert_eq!(seen.flags[1] & 2, 0);
    }
    #[test]
    fn back_faces_and_point_only() {
        let tri = [-DVec3::X - DVec3::Y, DVec3::X - DVec3::Y, DVec3::Y];
        for (double, expected) in [(false, 0), (true, 2)] {
            let p = VisibilityPass::new([tri].into_iter(), 0, 65, &[-DVec3::Z], double).unwrap();
            assert_eq!(p.cpu().flags, [expected]);
        }
    }
    #[test]
    fn a_probe_inside_a_room_never_sees_through_its_walls() {
        // Concentric inward-facing shells. Off-centre probes place the near
        // plane through several walls and exercise every side clipping plane.
        let mut tris = Vec::new();
        let axes = [DVec3::X, DVec3::Y, DVec3::Z];
        for scale in [1., 1.7] {
            for i in 0..3 {
                for sign in [-1., 1.] {
                    let center = axes[i] * sign;
                    let u = axes[(i + 1) % 3];
                    let v = axes[(i + 2) % 3] * -sign;
                    let [a, b, c, d] = [
                        center - u - v,
                        center + u - v,
                        center + u + v,
                        center - u + v,
                    ]
                    .map(|p| p * scale);
                    tris.extend([[a, b, c], [a, c, d]]);
                }
            }
        }
        for resolution in [65, 257] {
            let pass = VisibilityPass::new(
                tris.iter().copied(),
                0,
                resolution,
                &[DVec3::new(0.8, 0.12, 0.15), DVec3::new(0.32, 0.7, 0.82)],
                false,
            )
            .unwrap();
            let seen = pass.cpu();
            assert_eq!(&seen.flags[..12], &[2; 12]);
            assert_eq!(&seen.flags[12..], &[0; 12]);
        }
    }

    #[test]
    fn nested_grids() {
        for (g, n) in [(1, 26), (2, 98), (4, 386)] {
            let p = VisibilityPass::new(
                [[DVec3::ZERO, DVec3::X, DVec3::Y]].into_iter(),
                g,
                32,
                &[],
                false,
            )
            .unwrap();
            assert_eq!(p.views.len(), n);
        }
    }
}
