//! Negative-inside fields in metres. The two extractors share the same f64 lattice.
use glam::{DMat4, DVec2, DVec3};
use polykeel_core::PolykeelError;
mod extract;
pub use extract::{extract_dual_contouring, extract_surface_nets};
pub type Result<T> = std::result::Result<T, PolykeelError>;

#[derive(Clone, Debug)]
pub enum SdfNode {
    Sphere {
        center: DVec3,
        radius: f64,
    },
    Capsule {
        start: DVec3,
        end: DVec3,
        radius: f64,
    },
    Box {
        min: DVec3,
        size: DVec3,
    },
    RoundedBox {
        min: DVec3,
        size: DVec3,
        radius: f64,
    },
    Torus {
        center: DVec3,
        axis: DVec3,
        major_radius: f64,
        minor_radius: f64,
    },
    Cylinder {
        center: DVec3,
        axis: DVec3,
        radius: f64,
        height: f64,
    },
    Ellipsoid {
        center: DVec3,
        radii: DVec3,
    },
    Cone {
        center: DVec3,
        axis: DVec3,
        bottom_radius: f64,
        top_radius: f64,
        height: f64,
    },
    Plane {
        normal: DVec3,
        offset: f64,
    },
    HeightNoise {
        height: f64,
        amplitude: f64,
        freq: f64,
        octaves: u8,
        seed: u64,
    },
    Transform {
        inv_mat: DMat4,
        scale_bound: f64,
        child: Box<Self>,
    },
    NoiseDisplace {
        amplitude: f64,
        freq: f64,
        octaves: u8,
        seed: u64,
        child: Box<Self>,
    },
    Union(Box<Self>, Box<Self>),
    Difference(Box<Self>, Box<Self>),
    Intersection(Box<Self>, Box<Self>),
    SmoothUnion {
        k: f64,
        a: Box<Self>,
        b: Box<Self>,
    },
    SmoothDifference {
        k: f64,
        a: Box<Self>,
        b: Box<Self>,
    },
    SmoothIntersection {
        k: f64,
        a: Box<Self>,
        b: Box<Self>,
    },
}

fn smooth_min(a: f64, b: f64, k: f64) -> f64 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0., 1.);
    b + (a - b) * h - k * h * (1. - h)
}
fn radial(p: DVec3, axis: DVec3) -> DVec2 {
    let n = axis.normalize();
    let h = p.dot(n);
    DVec2::new((p - h * n).length(), h)
}
fn block(p: DVec3, min: DVec3, size: DVec3, r: f64) -> f64 {
    let q = (p - min - size * 0.5).abs() - size * 0.5 + r;
    q.max(DVec3::ZERO).length() + q.max_element().min(0.) - r
}

// Distance to the closest point on either the cap or the sloping segment.
fn cone(q: DVec2, rb: f64, rt: f64, h: f64) -> f64 {
    let cap = DVec2::new(
        (q.x - if q.y < 0. { rb } else { rt }).max(0.),
        q.y.abs() - h,
    );
    let side = DVec2::new(rt - rb, 2. * h);
    let v = q - DVec2::new(rb, -h);
    let d = v - side * (v.dot(side) / side.length_squared()).clamp(0., 1.);
    let dist = cap.length_squared().min(d.length_squared()).sqrt();
    if d.x < 0. && cap.y < 0. { -dist } else { dist }
}

fn noise(p: DVec3, seed: u64) -> f64 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * (3. - 2. * t);
    let mut sum = 0.;
    for i in 0..8 {
        let d = DVec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, (i >> 2) as f64);
        let [x, y, z] = (cell + d).as_i64vec3().to_array().map(|i| i as u64);
        let mut n =
            seed ^ x.wrapping_mul(0x9e3779b97f4a7c15) ^ y.rotate_left(21) ^ z.rotate_left(43);
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        n ^= n >> 31;
        let w = DVec3::ONE - (d - t).abs();
        sum += w.x * w.y * w.z * (n as f64 * (2. / u64::MAX as f64) - 1.);
    }
    sum
}
fn fbm(mut p: DVec3, octaves: u8, seed: u64) -> f64 {
    let (mut sum, mut norm, mut w) = (0., 0., 1.);
    for i in 0..octaves {
        sum += noise(p, seed.wrapping_add(i as u64)) * w;
        norm += w;
        p *= 2.;
        w *= 0.5;
    }
    sum / norm
}

impl SdfNode {
    /// Validate once, before evaluating a grid. Displacement and non-uniform
    /// transforms preserve the sign convention but need not be exact distances.
    pub fn validate(&self) -> Result<()> {
        use SdfNode::*;
        let pos = |v: f64| v.is_finite() && v > 0.;
        let axis_ok = |v: DVec3| pos(v.length_squared());
        let valid = match *self {
            Sphere { center, radius } => center.is_finite() && pos(radius),
            Capsule { start, end, radius } => start.is_finite() && end.is_finite() && pos(radius),
            Box { min, size } => min.is_finite() && size.is_finite() && pos(size.min_element()),
            RoundedBox { min, size, radius } => {
                min.is_finite()
                    && size.is_finite()
                    && pos(radius)
                    && radius * 2. <= size.min_element()
            }
            Torus {
                center,
                axis,
                major_radius,
                minor_radius,
            } => {
                center.is_finite()
                    && axis_ok(axis)
                    && pos(minor_radius)
                    && major_radius.is_finite()
                    && major_radius > minor_radius
            }
            Cylinder {
                center,
                axis,
                radius,
                height,
            } => center.is_finite() && axis_ok(axis) && pos(radius) && pos(height),
            Ellipsoid { center, radii } => {
                center.is_finite() && radii.is_finite() && pos(radii.min_element())
            }
            Cone {
                center,
                axis,
                bottom_radius,
                top_radius,
                height,
            } => {
                center.is_finite()
                    && axis_ok(axis)
                    && pos(height)
                    && bottom_radius >= 0.
                    && top_radius >= 0.
                    && pos(bottom_radius + top_radius)
            }
            Plane { normal, offset } => axis_ok(normal) && offset.is_finite(),
            HeightNoise {
                height,
                amplitude,
                freq,
                octaves,
                ..
            } => {
                height.is_finite()
                    && amplitude.is_finite()
                    && pos(freq)
                    && (1..=32).contains(&octaves)
            }
            Transform {
                inv_mat,
                scale_bound,
                ref child,
            } => {
                child.validate()?;
                inv_mat.is_finite() && pos(inv_mat.determinant().abs()) && pos(scale_bound)
            }
            NoiseDisplace {
                amplitude,
                freq,
                octaves,
                ref child,
                ..
            } => {
                child.validate()?;
                amplitude.is_finite() && pos(freq) && (1..=32).contains(&octaves)
            }
            Union(ref a, ref b) | Difference(ref a, ref b) | Intersection(ref a, ref b) => {
                a.validate()?;
                b.validate()?;
                true
            }
            SmoothUnion { k, ref a, ref b }
            | SmoothDifference { k, ref a, ref b }
            | SmoothIntersection { k, ref a, ref b } => {
                a.validate()?;
                b.validate()?;
                pos(k)
            }
        };
        valid
            .then_some(())
            .ok_or(PolykeelError::InvalidGeometry("invalid SDF parameters"))
    }
    pub fn eval(&self, p: DVec3) -> f64 {
        use SdfNode::*;
        match *self {
            Sphere { center, radius } => p.distance(center) - radius,
            Capsule { start, end, radius } => {
                let d = end - start;
                let t = if d == DVec3::ZERO {
                    0.
                } else {
                    ((p - start).dot(d) / d.length_squared()).clamp(0., 1.)
                };
                (p - start - t * d).length() - radius
            }
            Box { min, size } => block(p, min, size, 0.),
            RoundedBox { min, size, radius } => block(p, min, size, radius),
            Torus {
                center,
                axis,
                major_radius,
                minor_radius,
            } => (radial(p - center, axis) - DVec2::X * major_radius).length() - minor_radius,
            Cylinder {
                center,
                axis,
                radius,
                height,
            } => {
                let q = radial(p - center, axis).abs() - DVec2::new(radius, height * 0.5);
                q.max(DVec2::ZERO).length() + q.max_element().min(0.)
            }
            Ellipsoid { center, radii } => {
                let q = (p - center) / radii;
                let k = q.length();
                if k == 0. {
                    -radii.min_element()
                } else {
                    k * (k - 1.) / (q / radii).length()
                }
            }
            Cone {
                center,
                axis,
                bottom_radius,
                top_radius,
                height,
            } => cone(
                radial(p - center, axis),
                bottom_radius,
                top_radius,
                height * 0.5,
            ),
            Plane { normal, offset } => normal.normalize().dot(p) - offset,
            HeightNoise {
                height,
                amplitude,
                freq,
                octaves,
                seed,
            } => p.y - height - amplitude * fbm(p.with_y(0.) * freq, octaves, seed),
            Transform {
                inv_mat,
                scale_bound,
                ref child,
            } => child.eval(inv_mat.transform_point3(p)) * scale_bound,
            NoiseDisplace {
                amplitude,
                freq,
                octaves,
                seed,
                ref child,
            } => child.eval(p) + amplitude * fbm(p * freq, octaves, seed),
            Union(ref a, ref b) => a.eval(p).min(b.eval(p)),
            Difference(ref a, ref b) => a.eval(p).max(-b.eval(p)),
            Intersection(ref a, ref b) => a.eval(p).max(b.eval(p)),
            SmoothUnion { k, ref a, ref b } => smooth_min(a.eval(p), b.eval(p), k),
            SmoothDifference { k, ref a, ref b } => -smooth_min(-a.eval(p), b.eval(p), k),
            SmoothIntersection { k, ref a, ref b } => -smooth_min(-a.eval(p), -b.eval(p), k),
        }
    }
    pub fn gradient(&self, p: DVec3) -> DVec3 {
        self.derivative(p, 1e-6)
    }
    fn derivative(&self, p: DVec3, h: f64) -> DVec3 {
        DVec3::from_array(
            [DVec3::X, DVec3::Y, DVec3::Z]
                .map(|e| (self.eval(p + h * e) - self.eval(p - h * e)) / (2. * h)),
        )
    }
}
