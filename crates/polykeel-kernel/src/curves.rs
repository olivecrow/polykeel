use crate::primitives::circle;
use crate::profile_ops::{cap, rings, strip};
use crate::*;
use glam::DQuat;
use polykeel_mesh::Profile2D;

mod distance;
pub use distance::{PathDistribution, PathPlacement, PathSampling};

#[derive(Clone, Debug)]
pub enum CurvePath {
    Polyline(Vec<DVec3>),
    CubicBezier([DVec3; 4]),
    CatmullRom(Vec<DVec3>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameMode {
    Bishop,
    Upright,
}
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: DVec3,
    pub tangent: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}
fn tangent(v: DVec3) -> Result<DVec3> {
    v.try_normalize().ok_or_else(|| {
        error(
            Code::SweepDegenerateTangent,
            "zero, vertical or reversed tangent",
        )
    })
}
fn bezier([a, b, c, d]: [DVec3; 4], t: f64) -> (DVec3, DVec3) {
    let (p, q, r) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
    let (l, h) = (p.lerp(q, t), q.lerp(r, t));
    (l.lerp(h, t), h - l)
}
fn path_frame(
    origin: DVec3,
    t: DVec3,
    mode: FrameMode,
    up_hint: DVec3,
    previous: Option<&Frame>,
) -> Result<Frame> {
    let (u, v) = if mode == FrameMode::Upright {
        (tangent(DVec3::Y.cross(t))?, DVec3::Y)
    } else {
        let up = if let Some(last) = previous {
            DQuat::from_rotation_arc(last.tangent, t) * last.v
        } else if up_hint.cross(t).length_squared() > 1e-16 {
            up_hint
        } else {
            [DVec3::X, DVec3::Y, DVec3::Z][t.abs().min_position()]
        };
        let u = tangent(up.cross(t))?;
        (u, t.cross(u))
    };
    Ok(Frame {
        origin,
        tangent: t,
        u,
        v,
    })
}

/// Uniform Catmull–Rom spans as exact cubics, including the wraparound tangents.
pub fn catmull_cubics(
    points: &[DVec3],
    closed: bool,
    tension: f64,
) -> impl Iterator<Item = [DVec3; 4]> {
    let n = points.len();
    let count = if closed { n } else { n.saturating_sub(1) };
    let scale = (1. - tension) / 6.;
    (0..count).map(move |i| {
        let (a, b) = (points[i], points[(i + 1) % n]);
        let prev = if i > 0 || closed {
            points[(i + n - 1) % n]
        } else {
            2. * a - b
        };
        let next = if i + 2 < n || closed {
            points[(i + 2) % n]
        } else {
            2. * b - a
        };
        [a, a + scale * (b - prev), b - scale * (next - a), b]
    })
}

impl CurvePath {
    fn samples(&self, steps: usize) -> Result<Vec<(DVec3, DVec3)>> {
        segments(steps, 1)?;
        let (span, points) = match self {
            Self::Polyline(p) if p.len() >= 2 => (p.len() - 1, p.as_slice()),
            Self::CubicBezier(p) => (1, p.as_slice()),
            Self::CatmullRom(p) if p.len() >= 3 => (p.len() - 1, p.as_slice()),
            _ => return Err(Invalid("insufficient control points")),
        };
        let total = steps.max(span);
        segments(total, 1)?;
        if points.iter().any(|p| !p.is_finite()) {
            return Err(PolykeelError::NonFinite);
        }
        let mut out = Vec::with_capacity(total + 1);
        for j in 0..span {
            let (a, b) = (points[j], points[j + 1]);
            let prev = if j == 0 { 2. * a - b } else { points[j - 1] };
            let next = if j + 2 < points.len() {
                points[j + 2]
            } else {
                2. * b - a
            };
            let n = (j + 1) * total / span - j * total / span;
            for i in 0..n + usize::from(j + 1 == span) {
                let t = i as f64 / n as f64;
                let (p, d) = match self {
                    Self::Polyline(_) => {
                        let d = tangent(b - a)?;
                        let dir = if i == 0 && j != 0 {
                            d + tangent(a - prev)?
                        } else {
                            d
                        };
                        (a.lerp(b, t), dir)
                    }
                    Self::CubicBezier(c) => bezier(*c, t),
                    Self::CatmullRom(_) => {
                        bezier([a, a + (b - prev) / 6., b - (next - a) / 6., b], t)
                    }
                };
                out.push((p, tangent(d)?));
            }
        }
        if out
            .windows(2)
            .any(|w| w[0].0.distance(w[1].0) < 1e-5 || w[0].1.dot(w[1].1) < -1. + 1e-10)
        {
            return Err(error(
                Code::SweepDegenerateTangent,
                "degenerate path segment",
            ));
        }
        Ok(out)
    }
    pub fn sample(&self, steps: usize) -> Result<Vec<DVec3>> {
        Ok(self.samples(steps)?.into_iter().map(|s| s.0).collect())
    }
    pub fn frames(&self, mode: FrameMode, up_hint: DVec3, steps: usize) -> Result<Vec<Frame>> {
        let samples = self.samples(steps)?;
        if !up_hint.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        let mut out: Vec<Frame> = Vec::with_capacity(samples.len());
        for (origin, t) in samples {
            out.push(path_frame(origin, t, mode, up_hint, out.last())?);
        }
        Ok(out)
    }
}

/// Rotate using cumulative arc length, then intersect incoming polyline
/// rails with the angle bisector at each knot.
fn sections(
    path: &CurvePath,
    mode: FrameMode,
    up: DVec3,
    steps: usize,
    twist: f64,
    points: &[DVec2],
    miter_limit: f64,
) -> Result<Vec<Vec<DVec3>>> {
    let frames = path.frames(mode, up, steps)?;
    if !twist.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    budget(frames.len(), points.len())?;
    let total: f64 = frames
        .windows(2)
        .map(|w| w[0].origin.distance(w[1].origin))
        .sum();
    let mut length = 0.;
    let mut out = Vec::new();
    for (i, &f) in frames.iter().enumerate() {
        if i > 0 {
            length += f.origin.distance(frames[i - 1].origin);
        }
        let rot = DVec2::from_angle(twist.to_radians() * length / total);
        let mut u = f.u;
        let mut v = f.v;
        if matches!(path, CurvePath::Polyline(_)) && i > 0 && i + 1 < frames.len() {
            let flatten = |p: DVec3| {
                if mode == FrameMode::Upright {
                    p.with_y(0.)
                } else {
                    p
                }
            };
            let a = tangent(flatten(f.origin - frames[i - 1].origin))?;
            let b = tangent(flatten(frames[i + 1].origin - f.origin))?;
            let bisector = tangent(a + b)?;
            let cos = bisector.dot(a);
            if cos * miter_limit < 1. - 1e-12 {
                return Err(error(Code::SweepSelfIntersection, "miter limit exceeded"));
            }
            if mode == FrameMode::Upright {
                u = DVec3::Y.cross(bisector);
            }
            if let Some(miter) = (b - a).try_normalize() {
                let expand = |v: DVec3| v + miter * miter.dot(v) * (1. / cos - 1.);
                u = expand(u);
                v = expand(v);
            }
        }
        out.push(
            points
                .iter()
                .map(|&p| {
                    let q = rot.rotate(p);
                    f.origin + q.x * u + q.y * v
                })
                .collect::<Vec<_>>(),
        );
    }
    for (pair, axis) in out.windows(2).zip(frames.windows(2)) {
        let dir = axis[1].origin - axis[0].origin;
        if pair[0]
            .iter()
            .zip(&pair[1])
            .any(|(&a, &b)| (b - a).dot(dir) <= 0.)
        {
            return Err(error(
                Code::SweepSelfIntersection,
                "section reverses adjacent strip",
            ));
        }
    }
    Ok(out)
}
pub fn sweep(
    profile: &Profile2D,
    path: &CurvePath,
    mode: FrameMode,
    up: DVec3,
    steps: usize,
    caps: Caps,
) -> Result<Generated> {
    sweep_with_miter_limit(profile, path, mode, up, steps, caps, 4.)
}
pub fn sweep_with_miter_limit(
    profile: &Profile2D,
    path: &CurvePath,
    mode: FrameMode,
    up: DVec3,
    steps: usize,
    caps: Caps,
    miter_limit: f64,
) -> Result<Generated> {
    if !miter_limit.is_finite() || miter_limit < 1. {
        return Err(Invalid("invalid miter limit"));
    }
    sweep_twist(profile, path, mode, up, steps, caps, 0., miter_limit)
}
#[allow(clippy::too_many_arguments)]
fn sweep_twist(
    profile: &Profile2D,
    path: &CurvePath,
    mode: FrameMode,
    up: DVec3,
    steps: usize,
    caps: Caps,
    twist: f64,
    miter_limit: f64,
) -> Result<Generated> {
    profile.validate()?;
    let points: Vec<_> = rings(profile).flatten().copied().collect();
    let rows = sections(path, mode, up, steps, twist, &points, miter_limit)?;
    let count = rows.len();
    let mut out = Generated::default();
    out.mesh.vertices = rows.into_iter().flatten().collect();
    let side = out.template("sweep", "side", &RoleTags::new())?;
    let n = points.len() as u32;
    for j in 0..count - 1 {
        let mut a = j as u32 * n;
        for ring in rings(profile) {
            strip(&mut out, &side, a, a + n, ring.len(), true);
            a += ring.len() as u32;
        }
    }
    for (enable, off, flip, role) in [
        (caps.start(), 0, true, "cap.start"),
        (caps.end(), (count - 1) as u32 * n, false, "cap.end"),
    ] {
        if enable {
            let t = out.template("sweep", role, &RoleTags::new())?;
            cap(&mut out, profile, off, flip, &t)?;
        }
    }
    Ok(out)
}

fn resample(row: &[DVec3], count: usize, closed: bool) -> Result<Vec<DVec3>> {
    let mut path = row.to_vec();
    if closed {
        path.push(row[0]);
    }
    let mut lengths = vec![0.];
    for pair in path.windows(2) {
        let d = pair[0].distance(pair[1]);
        positive(&[d])?;
        lengths.push(lengths.last().unwrap() + d);
    }
    let step = lengths.last().unwrap() / (count - usize::from(!closed)) as f64;
    let mut j = 0;
    Ok((0..count)
        .map(|i| {
            let d = step * i as f64;
            while j + 2 < path.len() && lengths[j + 1] < d {
                j += 1;
            }
            path[j].lerp(
                path[j + 1],
                (d - lengths[j]) / (lengths[j + 1] - lengths[j]),
            )
        })
        .collect())
}

pub fn loft(
    sections: &[Vec<DVec3>],
    closed_u: bool,
    closed_v: bool,
    caps: Caps,
) -> Result<Generated> {
    loft_with_sampling(sections, closed_u, closed_v, caps, false)
}

/// By default a loft resamples every ring at the maximum resolution. Opt in
/// to preserve ordered vertices on profiles that share a start and phase.
pub fn loft_with_sampling(
    sections: &[Vec<DVec3>],
    closed_u: bool,
    closed_v: bool,
    caps: Caps,
    preserve_samples: bool,
) -> Result<Generated> {
    let rows = sections.len();
    let n = sections.iter().map(Vec::len).max().unwrap_or(0);
    let minimum = 2 + usize::from(closed_u);
    if rows < 2 + usize::from(closed_v)
        || n < minimum
        || sections.iter().enumerate().any(|(i, r)| {
            let pole = r.len() == 1 && !closed_v && (i == 0 || i + 1 == rows);
            (!pole && r.len() < minimum) || r.iter().any(|p| !p.is_finite())
        })
        || (caps != Caps::None && (!closed_u || closed_v))
    {
        return Err(Invalid("loft section correspondence or caps"));
    }
    let counts = sections
        .iter()
        .map(|r| {
            if r.len() == 1 || preserve_samples {
                r.len()
            } else {
                n
            }
        })
        .collect::<Vec<_>>();
    let total = counts.iter().fold(0usize, |a, &b| a.saturating_add(b));
    budget(total, 1)?;
    let mut out = Generated::default();
    out.mesh.vertices.reserve(total);
    let mut starts = Vec::with_capacity(rows);
    for row in sections {
        starts.push(out.vertices.len() as u32);
        if preserve_samples || row.len() == 1 || row.len() == n {
            out.mesh.vertices.extend_from_slice(row);
        } else {
            out.mesh.vertices.extend(resample(row, n, closed_u)?);
        }
    }
    let t = out.template("loft", "side", &RoleTags::new())?;
    for j in 0..rows - usize::from(!closed_v) {
        let next = (j + 1) % rows;
        let (a, b) = (starts[j], starts[next]);
        if counts[j] > 1 && counts[next] > 1 {
            crate::profile_ops::sampled_strip(
                &mut out,
                &t,
                (a, counts[j]),
                (b, counts[next]),
                closed_u,
            );
        } else {
            let n = counts[j].max(counts[next]);
            for i in 0..n - usize::from(!closed_u) {
                let k = ((i + 1) % n) as u32;
                let i = i as u32;
                out.face(
                    &t,
                    if sections[j].len() == 1 {
                        [a, b + k, b + i]
                    } else {
                        [a + i, a + k, b]
                    },
                );
            }
        }
    }
    for (enable, row, flip, role) in [
        (caps.start(), 0, true, "cap.start"),
        (caps.end(), rows - 1, false, "cap.end"),
    ] {
        if enable && sections[row].len() > 1 {
            let mut v: Vec<_> = (starts[row]..starts[row] + counts[row] as u32).collect();
            if flip {
                v.reverse();
            }
            let t = out.template("loft", role, &RoleTags::new())?;
            out.face(&t, v);
        }
    }
    let mesh = out.to_trimesh()?;
    let sealed = closed_v
        || (caps.start() || sections[0].len() == 1)
            && (caps.end() || sections[rows - 1].len() == 1);
    if closed_u && sealed && mesh.signed_volume()? < 0. {
        out.mesh.faces.iter_mut().for_each(reverse);
    }
    Ok(out)
}
pub fn make_tube(
    path: &CurvePath,
    outer: f64,
    inner: f64,
    sides: usize,
    steps: usize,
    twist_deg: f64,
) -> Result<Generated> {
    if inner < 0. || inner >= outer || !inner.is_finite() {
        return Err(Invalid("invalid tube radii"));
    }
    let holes = if inner > 0. {
        vec![circle(inner, sides)?]
    } else {
        vec![]
    };
    let p = Profile2D::new(circle(outer, sides)?, holes)?;
    sweep_twist(
        &p,
        path,
        FrameMode::Bishop,
        DVec3::Y,
        steps,
        Caps::Both,
        twist_deg,
        4.,
    )?
    .named("tube")
}
pub fn make_rope(
    path: &CurvePath,
    radius: f64,
    sides: usize,
    steps: usize,
    twist_deg: f64,
) -> Result<Generated> {
    make_tube(path, radius, 0., sides, steps, twist_deg)?.named("rope")
}
fn rectangle(width: f64, height: f64, y: f64) -> Result<Profile2D> {
    positive(&[width, height])?;
    let x = width * 0.5;
    Profile2D::new(
        vec![
            DVec2::new(-x, y),
            DVec2::new(x, y),
            DVec2::new(x, y + height),
            DVec2::new(-x, y + height),
        ],
        vec![],
    )
}
pub fn make_ribbon(
    path: &CurvePath,
    width: f64,
    thickness: f64,
    up: DVec3,
    steps: usize,
    twist_deg: f64,
) -> Result<Generated> {
    positive(&[width])?;
    if thickness == 0. {
        let p = DVec2::X * width * 0.5;
        return loft(
            &sections(path, FrameMode::Bishop, up, steps, twist_deg, &[-p, p], 4.)?,
            false,
            false,
            Caps::None,
        )?
        .named("ribbon");
    }
    sweep_twist(
        &rectangle(width, thickness, -thickness * 0.5)?,
        path,
        FrameMode::Bishop,
        up,
        steps,
        Caps::Both,
        twist_deg,
        4.,
    )?
    .named("ribbon")
}
pub fn make_curve_wall(
    path: &CurvePath,
    height: f64,
    thickness: f64,
    steps: usize,
) -> Result<Generated> {
    sweep(
        &rectangle(thickness, height, 0.)?,
        path,
        FrameMode::Upright,
        DVec3::Y,
        steps,
        Caps::Both,
    )?
    .named("curve_wall")
}
pub fn make_curve_shell(
    profile: &Profile2D,
    path: &CurvePath,
    thickness: f64,
    offset: f64,
    steps: usize,
) -> Result<Generated> {
    let mut m = sweep(
        profile,
        path,
        FrameMode::Bishop,
        DVec3::Y,
        steps,
        Caps::None,
    )?;
    m.mesh = solidify(&m, SolidifyMode::Shell, thickness, offset, true)?;
    m.named("curve_shell")
}
pub fn make_molding(
    profile: &Profile2D,
    path: &CurvePath,
    mode: FrameMode,
    steps: usize,
) -> Result<Generated> {
    sweep(profile, path, mode, DVec3::Y, steps, Caps::Both)?.named("molding")
}
