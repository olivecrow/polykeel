use crate::*;
use polykeel_mesh::{Profile2D, edge_key};
use std::f64::consts::{PI, TAU};

pub(crate) fn circle(radius: f64, n: usize) -> Result<Vec<DVec2>> {
    positive(&[radius])?;
    segments(n, 3)?;
    positive(&[2. * radius * (PI / n as f64).sin()])?;
    Ok((0..n)
        .map(|i| DVec2::from_angle(i as f64 * TAU / n as f64) * radius)
        .collect())
}
fn placed(mut m: Generated, center: DVec3) -> Result<Generated> {
    if !center.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    for v in &mut m.mesh.vertices {
        *v += center;
        if !v.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
    }
    Ok(m)
}
pub fn make_box(min: DVec3, size: DVec3, chamfer: f64) -> Result<Generated> {
    positive(&size.to_array())?;
    if !min.is_finite() || !(min + size).is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    let p = Profile2D::new(
        vec![
            DVec2::ZERO,
            DVec2::X * size.x,
            size.truncate(),
            DVec2::Y * size.y,
        ],
        vec![],
    )?;
    let mut m = extrude_profile(&p, size.z, DVec3::Z, Caps::Both, chamfer, &RoleTags::new())?;
    m.provenance = ProvenanceTable::default();
    for f in &mut m.mesh.faces {
        let n = normal(&m.mesh.vertices, &f.vertices)?;
        let role = match n.abs().max_position() {
            0 if n.x.abs() > 0.999999 => {
                if n.x > 0. {
                    "positive_x"
                } else {
                    "negative_x"
                }
            }
            1 if n.y.abs() > 0.999999 => {
                if n.y > 0. {
                    "positive_y"
                } else {
                    "negative_y"
                }
            }
            _ if n.z.abs() > 0.999999 => {
                if n.z > 0. {
                    "positive_z"
                } else {
                    "negative_z"
                }
            }
            _ => "chamfer",
        };
        f.face_group = Some(FaceGroupId::new(role)?);
        f.provenance = m.provenance.intern(record("box", role, vec![])?)?;
    }
    placed(m, min)
}
pub fn make_cylinder(
    center: DVec3,
    axis: DVec3,
    radius: f64,
    height: f64,
    n: usize,
) -> Result<Generated> {
    positive(&[radius])?;
    make_cone(center, axis, radius, radius, height, n)
}
pub fn make_cone(
    center: DVec3,
    axis: DVec3,
    bottom_radius: f64,
    top_radius: f64,
    height: f64,
    n: usize,
) -> Result<Generated> {
    positive(&[height])?;
    segments(n, 3)?;
    let axis = unit(axis)?;
    if bottom_radius == 0. && top_radius == 0. {
        return Err(Invalid("two apexes"));
    }
    let x = unit(DVec3::X - axis.x * axis).unwrap_or(DVec3::Z);
    let z = axis.cross(x);
    let mut m = Generated::default();
    let op = if bottom_radius == top_radius {
        "cylinder"
    } else {
        "cone"
    };
    for (r, s, role) in [
        (bottom_radius, -1., "start_cap"),
        (top_radius, 1., "end_cap"),
    ] {
        let c = axis * (s * height * 0.5);
        if r == 0. {
            let id = m.point(c);
            let pole = m.template(op, "pole", &RoleTags::new())?;
            m.vertex_provenance.insert(id, pole.provenance);
            continue;
        }
        let first = m.vertices.len() as u32;
        for v in circle(r, n)? {
            m.point(c + x * v.x + z * v.y);
        }
        let mut v: Vec<_> = (first..first + n as u32).collect();
        if s < 0. {
            v.reverse();
        }
        let t = m.template(op, role, &RoleTags::new())?;
        m.face(&t, v);
    }
    let t = m.template(op, "side", &RoleTags::new())?;
    let n = n as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        if bottom_radius == 0. {
            m.face(&t, [0, 1 + j, 1 + i]);
        } else if top_radius == 0. {
            m.face(&t, [i, j, n]);
        } else {
            m.face(&t, [i, j, j + n, i + n]);
        }
    }
    placed(m, center)
}
pub fn make_prism(sides: usize, radius: f64, height: f64) -> Result<Generated> {
    let mut m = make_cylinder(DVec3::ZERO, DVec3::Y, radius, height, sides)?;
    for i in 0..sides {
        let role = format!("side.{i}");
        let t = m.template("prism", &role, &RoleTags::new())?;
        m.mesh.faces[2 + i].face_group = t.face_group;
        m.mesh.faces[2 + i].provenance = t.provenance;
    }
    m.named("prism")
}
pub fn make_sphere(center: DVec3, radius: f64, n: usize, rings: usize) -> Result<Generated> {
    positive(&[radius])?;
    segments(rings, 2)?;
    let mut path = vec![DVec2::new(0., -radius)];
    path.extend(
        (1..rings).map(|j| radius * DVec2::from_angle(PI * (j as f64 / rings as f64 - 0.5))),
    );
    path.push(DVec2::new(0., radius));
    placed(
        lathe(&path, DVec3::Y, 360., n, true, Caps::Both, &RoleTags::new())?.named("sphere")?,
        center,
    )
}
pub fn make_capsule(
    center: DVec3,
    axis: DVec3,
    radius: f64,
    height: f64,
    n: usize,
    rings: usize,
) -> Result<Generated> {
    positive(&[height, radius])?;
    segments(rings, 1)?;
    let d = height * 0.5 - radius;
    if d < 0. {
        return Err(Invalid("height smaller than diameter"));
    }
    let mut path = vec![DVec2::new(0., -height * 0.5)];
    for i in 1..2 * rings {
        let v = radius * DVec2::from_angle((i as f64 / rings as f64 - 1.) * PI * 0.5);
        if i <= rings {
            path.push(v - DVec2::Y * d);
        }
        if i > rings || (i == rings && d > 0.) {
            path.push(v + DVec2::Y * d);
        }
    }
    path.push(DVec2::new(0., height * 0.5));
    placed(
        lathe(&path, axis, 360., n, true, Caps::Both, &RoleTags::new())?.named("capsule")?,
        center,
    )
}
pub fn make_torus(
    center: DVec3,
    axis: DVec3,
    major: f64,
    minor: f64,
    n: usize,
    m: usize,
) -> Result<Generated> {
    positive(&[major - minor])?;
    let mut path = circle(minor, m)?;
    for p in &mut path {
        p.x += major;
    }
    path.push(path[0]);
    placed(
        lathe(&path, axis, 360., n, true, Caps::Both, &RoleTags::new())?.named("torus")?,
        center,
    )
}
pub fn make_icosphere(center: DVec3, radius: f64, subdivisions: usize) -> Result<Generated> {
    positive(&[radius])?;
    if subdivisions > 5 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "icosphere subdivisions > 5",
        ));
    }
    let phi = (1. + 5f64.sqrt()) * 0.5;
    let mut out = Generated::default();
    for a in [-1., 1.] {
        for b in [-phi, phi] {
            out.mesh.vertices.extend([
                DVec3::new(0., a, b),
                DVec3::new(a, b, 0.),
                DVec3::new(b, 0., a),
            ]);
        }
    }
    out.mesh
        .vertices
        .sort_by(|a, b| a.to_array().partial_cmp(&b.to_array()).unwrap());
    let mut faces = vec![];
    for i in 0..12 {
        for j in i + 1..12 {
            for k in j + 1..12 {
                let [a, b, c] = [i, j, k].map(|v| out.vertices[v as usize]);
                if a.distance_squared(b)
                    .max(a.distance_squared(c))
                    .max(b.distance_squared(c))
                    < 4.01
                {
                    faces.push(if (b - a).cross(c - a).dot(a) > 0. {
                        [i, j, k]
                    } else {
                        [i, k, j]
                    });
                }
            }
        }
    }
    for v in &mut out.mesh.vertices {
        *v = v.normalize();
    }
    for _ in 0..subdivisions {
        let mut mids = BTreeMap::new();
        for &[a, b, c] in &faces {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                mids.insert(edge_key(u, v), 0);
            }
        }
        for (&(a, b), id) in &mut mids {
            *id = out.point((out.vertices[a as usize] + out.vertices[b as usize]).normalize());
        }
        let mut children = Vec::with_capacity(4 * faces.len());
        for [a, b, c] in faces {
            let [x, y, z] = [(a, b), (b, c), (c, a)].map(|(i, j)| mids[&edge_key(i, j)]);
            children.extend([[a, x, z], [b, y, x], [c, z, y], [x, y, z]]);
        }
        for f in &mut children {
            let i = if f[1] < f[0] && f[1] < f[2] {
                1
            } else if f[2] < f[0] {
                2
            } else {
                0
            };
            f.rotate_left(i);
        }
        faces = children;
    }
    faces.sort_unstable();
    for v in &mut out.mesh.vertices {
        *v *= radius;
    }
    let t = out.template("icosphere", "surface", &RoleTags::new())?;
    for f in faces {
        out.face(&t, f);
    }
    placed(out, center)
}
#[derive(Clone, Copy, Debug, Default)]
pub enum ArchStyle {
    #[default]
    Round,
    Pointed,
    Ogee,
}
pub fn make_arch(
    width: f64,
    height: f64,
    depth: f64,
    arch_height: f64,
    n: usize,
) -> Result<Generated> {
    make_arch_styled(width, height, depth, arch_height, n, ArchStyle::Round)
}
pub fn make_arch_styled(
    width: f64,
    height: f64,
    depth: f64,
    arch_height: f64,
    n: usize,
    style: ArchStyle,
) -> Result<Generated> {
    positive(&[width, height, arch_height])?;
    segments(n, 2)?;
    if arch_height > height || !n.is_multiple_of(2) {
        return Err(Invalid("arch requires a valid rise and a crown sample"));
    }
    let mut pts = vec![];
    if height > arch_height {
        pts.extend([DVec2::new(-width * 0.5, 0.), DVec2::new(width * 0.5, 0.)]);
    }
    for i in 0..=n {
        let t = 2. * i as f64 / n as f64;
        let u = t.min(2. - t);
        let side = if t <= 1. { 1. } else { -1. };
        let (s, c) = match style {
            ArchStyle::Round => (PI * t * 0.5).sin_cos(),
            // Two elliptical arcs meet at a cusp at the crown.
            ArchStyle::Pointed => {
                let (y, x) = (u * PI / 3.).sin_cos();
                (y / (PI / 3.).sin(), side * (2. * x - 1.))
            }
            // Reverse curvature halfway up each side.
            ArchStyle::Ogee => (u, side * (1. - u * u * (3. - 2. * u))),
        };
        pts.push(DVec2::new(
            width * 0.5 * c,
            height - arch_height + arch_height * s,
        ));
    }
    extrude_profile(
        &Profile2D::new(pts, vec![])?,
        depth,
        DVec3::Z,
        Caps::Both,
        0.,
        &RoleTags::new(),
    )?
    .named("arch")
}
pub fn make_grid(size: DVec2, nx: usize, ny: usize) -> Result<Generated> {
    segments(nx, 1)?;
    segments(ny, 1)?;
    budget(nx + 1, ny + 1)?;
    positive(&[size.x / nx as f64, size.y / ny as f64])?;
    let mut m = Generated::default();
    let t = m.template("grid", "surface", &RoleTags::new())?;
    for j in 0..=ny {
        for i in 0..=nx {
            let p = (DVec2::new(i as f64 / nx as f64, j as f64 / ny as f64) - 0.5) * size;
            let a = m.point(p.extend(0.));
            if i < nx && j < ny {
                let b = a + nx as u32 + 1;
                m.face(&t, [a, a + 1, b + 1, b]);
            }
        }
    }
    Ok(m)
}
pub fn make_plane(center: DVec3, size: DVec2, normal: DVec3) -> Result<Generated> {
    let mut m = make_grid(size, 1, 1)?;
    let (x, y) = frame_xy(normal)?;
    for v in &mut m.mesh.vertices {
        *v = x * v.x + y * v.y;
    }
    placed(m.named("plane")?, center)
}
fn frame_xy(n: DVec3) -> Result<(DVec3, DVec3)> {
    let n = unit(n)?;
    let x = unit(DVec3::Y.cross(n)).or_else(|_| unit(DVec3::Z.cross(n)))?;
    Ok((x, n.cross(x)))
}
pub fn make_disk(center: DVec3, radius: f64, normal: DVec3, n: usize) -> Result<Generated> {
    let (x, y) = frame_xy(normal)?;
    let mut m = Generated::default();
    let t = m.template("disk", "surface", &RoleTags::new())?;
    for p in circle(radius, n)? {
        m.point(x * p.x + y * p.y);
    }
    // A radial fan keeps triangles well shaped even for high segment counts.
    let c = m.point(DVec3::ZERO);
    for i in 0..c {
        m.face(&t, [c, i, (i + 1) % c]);
    }
    placed(m, center)
}
