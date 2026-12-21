use crate::*;
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::overlay::FloatOverlay,
    mesh::float::{
        outline::offset::OutlineOffset,
        style::{LineJoin, OutlineStyle},
    },
};
use polykeel_mesh::Profile2D;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Caps {
    None,
    Start,
    End,
    Both,
}
impl Caps {
    pub(crate) fn start(self) -> bool {
        matches!(self, Self::Start | Self::Both)
    }
    pub(crate) fn end(self) -> bool {
        matches!(self, Self::End | Self::Both)
    }
}
#[derive(Clone, Copy, Debug)]
pub enum ProfileOp {
    Union,
    Difference,
    Intersection,
}
pub(crate) fn rings(p: &Profile2D) -> impl Iterator<Item = &Vec<DVec2>> {
    std::iter::once(&p.outer).chain(&p.holes)
}
fn shape(p: &Profile2D) -> Vec<Vec<[f64; 2]>> {
    rings(p)
        .map(|r| r.iter().map(|v| v.to_array()).collect())
        .collect()
}
fn decode(shapes: Vec<Vec<Vec<[f64; 2]>>>) -> Result<Vec<Profile2D>> {
    shapes
        .into_iter()
        .map(|s| {
            let mut contours = s
                .into_iter()
                .map(|r| r.into_iter().map(DVec2::from_array).collect());
            Profile2D::new(
                contours.next().ok_or(Invalid("missing outer"))?,
                contours.collect(),
            )
        })
        .collect()
}
pub fn profile_boolean(op: ProfileOp, a: &Profile2D, b: &Profile2D) -> Result<Vec<Profile2D>> {
    a.validate()?;
    b.validate()?;
    let rule = match op {
        ProfileOp::Union => OverlayRule::Union,
        ProfileOp::Difference => OverlayRule::Difference,
        ProfileOp::Intersection => OverlayRule::Intersect,
    };
    decode(
        FloatOverlay::<[f64; 2], i64>::from_subj_and_clip(&shape(a), &shape(b))
            .overlay(rule, FillRule::NonZero),
    )
}
pub fn profile_offset(p: &Profile2D, distance: f64) -> Result<Vec<Profile2D>> {
    p.validate()?;
    if !distance.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if distance == 0. {
        return Ok(vec![p.clone()]);
    }
    decode(shape(p).outline_as::<i64>(&OutlineStyle::new(distance).line_join(LineJoin::Miter(0.1))))
}
fn width_error() -> PolykeelError {
    error(
        Code::ChamferWidthExceeded,
        "offset collapses an edge or changes ring topology",
    )
}
pub(crate) fn inset_loop(r: &[DVec2], width: f64) -> Result<Vec<DVec2>> {
    let n = r.len();
    let mut out = Vec::with_capacity(n);
    for (i, &p) in r.iter().enumerate() {
        let a = (p - r[(i + n - 1) % n]).normalize();
        let b = (r[(i + 1) % n] - p).normalize();
        out.push(p + width * (a + b).perp() / (1. + a.dot(b)));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        if (r[j] - r[i]).dot(out[j] - out[i]) <= 0. {
            return Err(width_error());
        }
    }
    Ok(out)
}
/// Cut back both incident edges by width. One segment gives a bevel.
pub fn profile_fillet(p: &Profile2D, width: f64, steps: usize) -> Result<Profile2D> {
    p.validate()?;
    segments(steps, 1)?;
    if width == 0. {
        return Ok(p.clone());
    }
    positive(&[width])?;
    let mut result = p.clone();
    for r in std::iter::once(&mut result.outer).chain(&mut result.holes) {
        let n = r.len();
        budget(n, steps + 1)?;
        let mut out = Vec::with_capacity(n * (steps + 1));
        for (i, &q) in r.iter().enumerate() {
            let a = r[(i + n - 1) % n] - q;
            let b = r[(i + 1) % n] - q;
            if b.length() <= 2. * width {
                return Err(width_error());
            }
            let (a, b) = (a.normalize(), b.normalize());
            if a.perp_dot(b).abs() < 1e-12 {
                out.push(q);
                continue;
            }
            let c = (a + b) * (width / (1. + a.dot(b)));
            let u = width * a - c;
            let angle = u.angle_to(width * b - c);
            for j in 0..=steps {
                out.push(q + c + DVec2::from_angle(angle * j as f64 / steps as f64).rotate(u));
            }
        }
        *r = out;
    }
    result.validate()?;
    Ok(result)
}
pub(crate) fn cap(
    out: &mut Generated,
    p: &Profile2D,
    offset: u32,
    flip: bool,
    t: &PolyFace,
) -> Result<()> {
    if p.holes.is_empty() {
        let mut v: Vec<_> = (offset..offset + p.outer.len() as u32).collect();
        if flip {
            v.reverse();
        }
        out.face(t, v);
        return Ok(());
    }
    #[cfg(feature = "csg-rust")]
    {
        let polys = rings(p)
            .map(|r| r.iter().map(|v| v.to_array().into()).collect())
            .collect();
        let tris = manifold_rust::polygon::triangulate(&polys, 1e-10, false);
        let pts: Vec<_> = rings(p).flatten().copied().collect();
        let mut area = 0.;
        for tri in tris {
            let mut v = [tri.x, tri.y, tri.z].map(|i| i as usize);
            if v.iter().any(|&i| i >= pts.len()) {
                return Err(Invalid("invalid cap index"));
            }
            let [a, b, c] = v.map(|i| pts[i]);
            let twice = (b - a).perp_dot(c - a);
            if twice <= 0. {
                return Err(Invalid("inverted cap"));
            }
            area += twice * 0.5;
            if flip {
                v.swap(1, 2);
            }
            out.face(t, v.map(|i| i as u32 + offset));
        }
        if (area - p.area()).abs() > 1e-9 * area.max(1.) {
            return Err(Invalid("cap area mismatch"));
        }
        Ok(())
    }
    #[cfg(not(feature = "csg-rust"))]
    Err(Invalid("holed cap triangulation requires csg-rust"))
}
pub(crate) fn strip(out: &mut Generated, t: &PolyFace, a: u32, b: u32, n: usize, closed: bool) {
    for i in 0..n - usize::from(!closed) {
        let j = ((i + 1) % n) as u32;
        let i = i as u32;
        let q = [a + i, a + j, b + j, b + i];
        strip_quad(out, t, q);
    }
}

fn strip_quad(out: &mut Generated, t: &PolyFace, q: [u32; 4]) {
    let [p, r, s, u] = q.map(|i| out.vertices[i as usize]);
    if (r - p).cross(s - p).normalize_or_zero().dot(u - p).abs() > 1e-8 {
        out.face(t, [q[0], q[1], q[2]]);
        out.face(t, [q[0], q[2], q[3]]);
    } else {
        out.face(t, q);
    }
}

/// Join corresponding phases, keeping both authored sampling densities.
/// Exact integer comparisons avoid rounding the final seam to a tiny face.
pub(crate) fn sampled_strip(
    out: &mut Generated,
    t: &PolyFace,
    first: (u32, usize),
    second: (u32, usize),
    closed: bool,
) {
    let ((a, n), (b, m)) = (first, second);
    if n == m {
        strip(out, t, a, b, n, closed);
        return;
    }
    let ends = usize::from(!closed);
    let (u, v) = (n - ends, m - ends);
    let (mut i, mut j) = (0, 0);
    while i < u || j < v {
        let ai = a + (i % n) as u32;
        let bj = b + (j % m) as u32;
        let an = a + ((i + 1) % n) as u32;
        let bn = b + ((j + 1) % m) as u32;
        let x = (i + 1) as u64 * v as u64;
        let y = (j + 1) as u64 * u as u64;
        match x.cmp(&y) {
            std::cmp::Ordering::Less => out.face(t, [ai, an, bj]),
            std::cmp::Ordering::Greater => out.face(t, [ai, bn, bj]),
            std::cmp::Ordering::Equal => strip_quad(out, t, [ai, an, bn, bj]),
        }
        i += usize::from(x <= y);
        j += usize::from(y <= x);
    }
}

pub fn extrude_profile(
    p: &Profile2D,
    depth: f64,
    dir: DVec3,
    caps: Caps,
    chamfer: f64,
    tags_by_role: &RoleTags,
) -> Result<Generated> {
    p.validate()?;
    positive(&[depth])?;
    let d = unit(dir)?;
    if (depth * d.z).abs() <= 1e-6 {
        return Err(Invalid("in-plane extrusion"));
    }
    let mut out = Generated::default();
    let mut inset = p.clone();
    let start = caps.start() && chamfer > 0.;
    let end = caps.end() && chamfer > 0.;
    if !chamfer.is_finite() || chamfer < 0. || chamfer * (start as u8 + end as u8) as f64 >= depth {
        return Err(width_error());
    }
    if chamfer > 0. {
        if d.z.abs() < 1. - 1e-12 || caps == Caps::None {
            return Err(width_error());
        }
        for r in std::iter::once(&mut inset.outer).chain(&mut inset.holes) {
            *r = inset_loop(r, chamfer)?;
        }
        inset.validate().map_err(|_| width_error())?;
    }
    let mut layers = vec![];
    if start {
        layers.push((&inset, 0., "cap.start.chamfer"));
    }
    layers.push((p, if start { chamfer } else { 0. }, "side"));
    layers.push((
        p,
        if end { depth - chamfer } else { depth },
        "cap.end.chamfer",
    ));
    if end {
        layers.push((&inset, depth, ""));
    }
    let count = rings(p).flatten().count() as u32;
    for (profile, z, _) in &layers {
        out.mesh
            .vertices
            .extend(rings(profile).flatten().map(|v| v.extend(0.) + d * *z));
    }
    for (l, (_, _, role)) in layers[..layers.len() - 1].iter().enumerate() {
        let t = out.template("extrude", role, tags_by_role)?;
        let mut a = l as u32 * count;
        for r in rings(p) {
            strip(&mut out, &t, a, a + count, r.len(), true);
            a += r.len() as u32;
        }
    }
    for (enabled, i, flip, role) in [
        (caps.start(), 0, true, "cap.start"),
        (caps.end(), layers.len() - 1, false, "cap.end"),
    ] {
        if enabled {
            let t = out.template("extrude", role, tags_by_role)?;
            cap(&mut out, layers[i].0, i as u32 * count, flip, &t)?;
        }
    }
    if d.z < 0. {
        out.mesh.faces.iter_mut().for_each(reverse);
    }
    Ok(out)
}

/// A repeated first profile point closes a toroidal meridian. Positive angles
/// rotate from +X toward -Z about +Y.
pub fn lathe(
    profile_rh: &[DVec2],
    axis: DVec3,
    angle_deg: f64,
    steps: usize,
    mode_solid: bool,
    caps: Caps,
    tags_by_role: &RoleTags,
) -> Result<Generated> {
    let axis = unit(axis)?;
    let full = angle_deg == 360.;
    segments(steps, if full { 3 } else { 1 })?;
    if !(0. < angle_deg && angle_deg <= 360.)
        || angle_deg / steps as f64 >= 180.
        || profile_rh.len() < 2
    {
        return Err(Invalid("invalid lathe extent"));
    }
    let closed = profile_rh.first() == profile_rh.last();
    let mut path = profile_rh.to_vec();
    if closed {
        path.pop();
    }
    if path.iter().all(|p| p.x == 0.) {
        return Err(error(Code::LatheAxisCrossing, "meridian lies on the axis"));
    }
    let n = steps + usize::from(!full);
    budget(n, path.len())?;
    if path.iter().enumerate().any(|(i, p)| {
        !p.is_finite() || p.x < 0. || (p.x == 0. && (closed || (i > 0 && i + 1 < path.len())))
    }) {
        return Err(error(
            Code::LatheAxisCrossing,
            "negative radius or interior pole",
        ));
    }
    let first = path[0];
    let last = path[path.len() - 1];
    let start = !closed && first.x > 0.;
    let end = !closed && last.x > 0.;
    if mode_solid && ((start && !caps.start()) || (end && !caps.end())) {
        return Err(Invalid("solid lathe needs caps"));
    }
    let added = start && caps.start();
    if added {
        path.insert(0, DVec2::new(0., first.y));
    }
    if end && caps.end() {
        path.push(DVec2::new(0., last.y));
    }
    for v in path.windows(2) {
        positive(&[v[0].distance(v[1])])?;
    }
    let area: f64 = path
        .iter()
        .zip(path.iter().cycle().skip(1))
        .map(|(a, b)| a.perp_dot(*b))
        .sum();
    if mode_solid || closed {
        Profile2D::new(path.clone(), vec![])?;
    }
    let rotate = if axis == DVec3::NEG_Y {
        glam::DQuat::from_rotation_x(std::f64::consts::PI)
    } else {
        glam::DQuat::from_rotation_arc(DVec3::Y, axis)
    };
    budget(n, path.len())?;
    let mut out = Generated::default();
    let mut rows = Vec::new();
    for p in &path {
        let start = out.vertices.len() as u32;
        rows.push(start);
        if p.x == 0. {
            let pole = out.template("lathe", "pole", tags_by_role)?;
            out.vertex_provenance.insert(start, pole.provenance);
        } else {
            positive(&[2. * p.x * (angle_deg.to_radians() * 0.5 / steps as f64).sin()])?;
        }
        for i in 0..if p.x == 0. { 1 } else { n } {
            let (s, c) = (angle_deg.to_radians() * i as f64 / steps as f64).sin_cos();
            out.point(rotate * DVec3::new(p.x * c, p.y, -p.x * s));
        }
    }
    let id = |j: usize, i: usize| rows[j] + if path[j].x == 0. { 0 } else { (i % n) as u32 };
    for j in 0..path.len() - usize::from(!closed) {
        let k = (j + 1) % path.len();
        let role = if added && j == 0 {
            "start_cap".to_owned()
        } else if end && caps.end() && k + 1 == path.len() {
            "end_cap".to_owned()
        } else {
            format!("lathe.band.{}", j - usize::from(added))
        };
        let mut t = out.template("lathe", &role, tags_by_role)?;
        if path[j].x == 0. || path[k].x == 0. {
            let mut r = out.provenance.get(t.provenance).unwrap().clone();
            r.tags.push("pole".into());
            if let Some(tags) = tags_by_role.get("pole") {
                r.tags.extend_from_slice(tags);
            }
            t.provenance = out.provenance.intern(r)?;
        }
        for i in 0..steps {
            let (a, b, c, d) = (id(j, i), id(j, i + 1), id(k, i + 1), id(k, i));
            if a == b {
                out.face(&t, [a, c, d]);
            } else if c == d {
                out.face(&t, [a, b, c]);
            } else {
                out.face(&t, [a, b, c, d]);
            }
        }
    }
    if mode_solid && !full {
        for (i, role) in [(0, "cut.start"), (steps, "cut.end")] {
            let t = out.template("lathe", role, tags_by_role)?;
            let mut v: Vec<_> = (0..path.len()).map(|j| id(j, i)).collect();
            if i > 0 {
                v.reverse();
            }
            out.face(&t, v);
        }
    }
    if (mode_solid || closed) && area < 0. {
        out.mesh.faces.iter_mut().for_each(reverse);
    }
    Ok(out)
}
