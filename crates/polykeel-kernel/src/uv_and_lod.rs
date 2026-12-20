pub use crate::qem::{qem_decimate, qem_decimate_poly};
use crate::*;
use glam::DMat4;
use std::{
    collections::BTreeSet,
    f64::consts::{PI, TAU},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvMethod {
    Planar,
    Box,
    Cylindrical,
    Spherical,
    WorldTiled,
}
fn planar_basis(axis: DVec3) -> [DVec3; 2] {
    let u = unit(DVec3::X - axis * axis.x).unwrap_or(DVec3::Z);
    [u, axis.cross(u)]
}

fn box_basis(dominant: usize, sign: f64) -> [DVec3; 2] {
    let axes = [DVec3::X, DVec3::Y, DVec3::Z];
    [sign * axes[(dominant + 1) % 3], axes[(dominant + 2) % 3]]
}

/// Linear part of a world tiling, in tiles per metre. A translation is safe for
/// repeat sampling only if its image is integral on every used face orientation.
pub fn tile_gradients(
    mesh: &PolyMesh,
    transform: DMat4,
    planar_axis: Option<DVec3>,
    tile_size: DVec2,
    rotate_deg: f64,
) -> Result<Vec<[DVec3; 2]>> {
    positive(&tile_size.to_array())?;
    let mut bases = Vec::new();
    if let Some(axis) = planar_axis {
        bases.push(planar_basis(unit(axis)?));
    } else {
        let mut seen = [[false; 2]; 3];
        let normal_matrix = transform.inverse().transpose();
        let sign = transform.determinant().signum();
        for face in &mesh.faces {
            let n = unit(normal_matrix.transform_vector3(normal(&mesh.vertices, &face.vertices)?))?
                * sign;
            let i = n.abs().max_position();
            let used = &mut seen[i][usize::from(n[i] > 0.)];
            if !*used {
                bases.push(box_basis(i, n[i].signum()));
                *used = true;
            }
        }
    }
    let (s, c) = rotate_deg.to_radians().sin_cos();
    Ok(bases
        .into_iter()
        .map(|[u, v]| {
            let (u, v) = (u / tile_size.x, v / tile_size.y);
            [c * u - s * v, s * u + c * v]
        })
        .collect())
}

#[allow(clippy::too_many_arguments)]
pub fn uv_project(
    mesh: &PolyMesh,
    channel: &str,
    method: UvMethod,
    tile_size: DVec2,
    origin: DVec3,
    axis: DVec3,
    rotate_deg: f64,
    world_transform: Option<DMat4>,
) -> Result<PolyMesh> {
    positive(&tile_size.to_array())?;
    if mesh.external_uvs.contains_key(channel) {
        return Err(error(
            Code::UvRebindRequired,
            "external channel already attached",
        ));
    }
    let transform = world_transform.unwrap_or(DMat4::IDENTITY);
    if channel.is_empty()
        || !transform.is_finite()
        || transform.determinant() == 0.
        || !origin.is_finite()
        || !rotate_deg.is_finite()
    {
        return Err(Invalid("invalid projection"));
    }
    let axis = unit(axis)?;
    let [u, v] = planar_basis(axis);
    let rotation = DVec2::from_angle(rotate_deg.to_radians());
    let mut out = mesh.clone();
    for f in &mut out.faces {
        let points = f
            .vertices
            .iter()
            .map(|&i| {
                mesh.vertices
                    .get(i as usize)
                    .map(|&p| transform.transform_point3(p) - origin)
                    .ok_or(Invalid("bad UV vertex"))
            })
            .collect::<Result<Vec<_>>>()?;
        if points.len() < 3 {
            return Err(Invalid("invalid UV face"));
        }
        let mut coords = Vec::with_capacity(points.len());
        let n = if matches!(method, UvMethod::Box | UvMethod::WorldTiled) {
            unit(
                points[1..]
                    .windows(2)
                    .map(|w| (w[0] - points[0]).cross(w[1] - points[0]))
                    .sum(),
            )?
        } else {
            axis
        };
        let dominant = n.abs().max_position();
        for &p in &points {
            let x = p.dot(u);
            let y = p.dot(v);
            let h = p.dot(axis);
            let uv = match method {
                UvMethod::Planar => DVec2::new(x, y),
                UvMethod::Box | UvMethod::WorldTiled => {
                    let [a, b] = box_basis(dominant, n[dominant].signum());
                    DVec2::new(p.dot(a), p.dot(b))
                }
                UvMethod::Cylindrical => DVec2::new(y.atan2(x) / TAU + 0.5, h),
                UvMethod::Spherical => {
                    DVec2::new(y.atan2(x) / TAU + 0.5, h.atan2(x.hypot(y)) / PI + 0.5)
                }
            };
            coords.push(uv);
        }
        if matches!(method, UvMethod::Cylindrical | UvMethod::Spherical) {
            // Poles have no intrinsic longitude. Resolve the seam first, then
            // give each pole corner the local mean longitude of its fan face.
            let pole = |p: DVec3| p.cross(axis).length_squared() < 1e-24;
            let (min, max) = coords
                .iter()
                .zip(&points)
                .filter(|(_, p)| !pole(**p))
                .map(|(uv, _)| uv)
                .fold((1f64, 0f64), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
            if max - min > 0.5 {
                for p in &mut coords {
                    if p.x < 0.5 {
                        p.x += 1.;
                    }
                }
            }
            if points.iter().any(|&p| pole(p)) {
                let mut sum = 0.;
                let mut count = 0;
                for (uv, &p) in coords.iter().zip(&points) {
                    if !pole(p) {
                        sum += uv.x;
                        count += 1;
                    }
                }
                if count > 0 {
                    for (uv, &p) in coords.iter_mut().zip(&points) {
                        if pole(p) {
                            uv.x = sum / count as f64;
                        }
                    }
                }
            }
        }
        f.corners.resize_with(points.len(), CornerAttr::default);
        for (c, p) in f.corners.iter_mut().zip(coords) {
            let uv = rotation.rotate(p / tile_size);
            if !uv.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            c.uvs.insert(channel.into(), uv);
        }
    }
    Ok(out)
}
/// Authored channels are transformed on a copy. External channels retain their
/// original stream and indices, with the derived values at "<channel>.transformed".
#[allow(clippy::too_many_arguments)]
pub fn uv_transform(
    mesh: &PolyMesh,
    channel: &str,
    scale: DVec2,
    offset: DVec2,
    rotate_deg: f64,
    flip_u: bool,
    flip_v: bool,
    pivot: DVec2,
    face_filter: Option<&BTreeSet<usize>>,
) -> Result<PolyMesh> {
    if !scale.is_finite() || !offset.is_finite() || !pivot.is_finite() || !rotate_deg.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if face_filter.is_some_and(|faces| faces.iter().any(|&i| i >= mesh.faces.len())) {
        return Err(Invalid("UV face selection outside mesh"));
    }
    let rot = DVec2::from_angle(rotate_deg.to_radians());
    let sign = DVec2::new(if flip_u { -1. } else { 1. }, if flip_v { -1. } else { 1. });
    let mut out = mesh.clone();
    let external = mesh.external_uvs.get(channel);
    let bad = || error(Code::UvRebindRequired, "missing or stale UV corner");
    let dest = if let Some(uv) = external {
        let dest = format!("{channel}.transformed");
        if uv.topology_hash != mesh.topology_hash()
            || uv.corner_mapping_hash != mesh.corner_mapping_hash()
            || mesh.external_uvs.contains_key(&dest)
            || uv.corner_indices.len() != mesh.faces.iter().map(|f| f.vertices.len()).sum::<usize>()
        {
            return Err(bad());
        }
        dest
    } else {
        channel.to_string()
    };
    let mut index = 0;
    for (i, f) in out.faces.iter_mut().enumerate() {
        f.corners.resize_with(f.vertices.len(), CornerAttr::default);
        for c in &mut f.corners {
            let mut p = if let Some(s) = external {
                *s.values
                    .get(*s.corner_indices.get(index).ok_or_else(bad)? as usize)
                    .ok_or_else(bad)?
            } else {
                *c.uvs.get(channel).ok_or_else(bad)?
            };
            if face_filter.is_none_or(|set| set.contains(&i)) {
                p = pivot + rot.rotate(scale * sign * (p - pivot)) + offset;
            }
            if !p.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            c.uvs.insert(dest.clone(), p);
            index += 1;
        }
    }
    Ok(out)
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProxyKind {
    Bounds,
    Box,
    Sphere,
    Capsule,
    ConvexHull,
}
pub fn make_proxy_collider(m: &TriMesh, kind: ProxyKind) -> Result<TriMesh> {
    m.validate()?;
    let bounds = m.compute_aabb().ok_or(Invalid("empty mesh"))?;
    let c = bounds.center();
    let size = bounds.size();
    match kind {
        ProxyKind::Box | ProxyKind::Bounds => make_box(bounds.min, size, 0.)?.to_trimesh(),
        ProxyKind::Sphere => {
            let radius = m.positions.iter().map(|p| p.distance(c)).fold(0., f64::max);
            // Compensate for the inradius of each tessellated latitude and
            // longitude band. An inscribed sphere can clip the source corners.
            make_sphere(c, radius / (PI / 32.).cos().powi(2), 32, 16)?.to_trimesh()
        }
        ProxyKind::Capsule => {
            let i = size.max_position();
            let axis = [DVec3::X, DVec3::Y, DVec3::Z][i];
            let radius = m
                .positions
                .iter()
                .map(|p| (*p - c).cross(axis).length())
                .fold(0., f64::max);
            let radius = radius / (PI / 32.).cos();
            make_capsule(c, axis, radius, size[i] + 2. * radius, 32, 8)?.to_trimesh()
        }
        ProxyKind::ConvexHull => convex_hull(m),
    }
}
#[cfg(feature = "csg-rust")]
fn convex_hull(m: &TriMesh) -> Result<TriMesh> {
    let points: Vec<_> = m.positions.iter().map(|p| p.to_array().into()).collect();
    let hull = manifold_rust::manifold::Manifold::hull(&points);
    if hull.status() != manifold_rust::types::Error::NoError || hull.is_empty() {
        return Err(Invalid("no solid hull"));
    }
    let gl = hull.get_mesh_gl64(-1);
    let out = TriMesh {
        positions: (0..gl.num_vert())
            .map(|i| gl.get_vert_pos(i).into())
            .collect(),
        indices: (0..gl.num_tri())
            .map(|i| gl.get_tri_verts(i).map(|v| v as u32))
            .collect(),
        ..Default::default()
    };
    if !out.check_manifold_stats()?.is_closed_manifold() || out.signed_volume()? <= 0. {
        return Err(Invalid("invalid hull"));
    }
    Ok(out)
}
#[cfg(not(feature = "csg-rust"))]
fn convex_hull(_: &TriMesh) -> Result<TriMesh> {
    Err(Invalid("convex hull requires csg-rust"))
}

pub fn make_projection_cage(low: &TriMesh, offset: f64) -> Result<TriMesh> {
    low.validate()?;
    positive(&[offset])?;
    let mut normals = vec![DVec3::ZERO; low.positions.len()];
    for &tri in &low.indices {
        let p = tri.map(|i| low.positions[i as usize]);
        let n = unit((p[1] - p[0]).cross(p[2] - p[0]))?;
        for i in 0..3 {
            let a = p[(i + 1) % 3] - p[i];
            let b = p[(i + 2) % 3] - p[i];
            normals[tri[i] as usize] += n * a.angle_between(b);
        }
    }
    let mut out = low.clone();
    for (p, n) in out.positions.iter_mut().zip(normals) {
        *p += unit(n)? * offset;
    }
    for &tri in &low.indices {
        let [a, b, c] = tri.map(|i| low.positions[i as usize]);
        let [u, v, w] = tri.map(|i| out.positions[i as usize]);
        if (b - a).cross(c - a).dot((v - u).cross(w - u)) <= 0. {
            return Err(error(Code::CageTopologyMismatch, "cage face inversion"));
        }
    }
    out.validate()?;
    Ok(out)
}

/// Clip in projector-local coordinates against all six planes without authoring a UV stream.
/// Offset is measured in target space, independent of projector scale.
pub fn project_decal(
    targets: &[&TriMesh],
    volume_transform: DMat4,
    volume_size: DVec3,
    normal_offset: f64,
) -> Result<TriMesh> {
    project_decal_compat(targets, volume_transform, volume_size, normal_offset, false)
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn project_decal_compat(
    targets: &[&TriMesh],
    volume_transform: DMat4,
    volume_size: DVec3,
    normal_offset: f64,
    legacy_snapshot: bool,
) -> Result<TriMesh> {
    positive(&volume_size.to_array())?;
    if !volume_transform.is_finite()
        || volume_transform.determinant() == 0.
        || !normal_offset.is_finite()
    {
        return Err(Invalid("invalid decal volume"));
    }
    let inv = volume_transform.inverse();
    let mut out = TriMesh::default();
    let mut uvs = vec![];
    for m in targets {
        m.validate()?;
        let mut vertices = std::collections::HashMap::new();
        for (fi, &tri) in m.indices.iter().enumerate() {
            let p = tri.map(|i| m.positions[i as usize]);
            let n = unit((p[1] - p[0]).cross(p[2] - p[0]))?;
            let mut polygon = p.map(|v| inv.transform_point3(v)).to_vec();
            for axis in 0..3 {
                for sign in [-1., 1.] {
                    let distance = |v: DVec3| v[axis] * sign - volume_size[axis] * 0.5;
                    let mut clipped = vec![];
                    for (&a, &b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
                        let (da, db) = (distance(a), distance(b));
                        if da <= 0. {
                            clipped.push(a);
                        }
                        if da * db < 0. {
                            clipped.push(a.lerp(b, da / (da - db)));
                        }
                    }
                    polygon = clipped;
                }
            }
            for i in 2..polygon.len() {
                let q = [polygon[0], polygon[i - 1], polygon[i]];
                let [a, b, c] = q.map(|v| volume_transform.transform_point3(v) + n * normal_offset);
                if (b - a).cross(c - a).length()
                    <= 1e-6 * a.distance(b).max(a.distance(c)).max(b.distance(c))
                {
                    continue;
                }
                let indices = [a, b, c].map(|p| {
                    let key = p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
                    *vertices.entry(key).or_insert_with(|| {
                        let j = out.positions.len() as u32;
                        out.positions.push(p);
                        j
                    })
                });
                out.indices.push(indices);
                out.corner_normals.extend([n; 3]);
                if legacy_snapshot {
                    uvs.extend(q.map(|v| (v / volume_size).truncate() + 0.5));
                }
                out.face_materials.push(
                    m.face_materials
                        .get(fi)
                        .cloned()
                        .unwrap_or(MaterialSlotId::new("default")?),
                );
                out.face_groups
                    .push(m.face_groups.get(fi).cloned().flatten());
                if let Some(&id) = m.face_provenance.get(fi) {
                    out.face_provenance.push(id);
                }
            }
        }
    }
    if legacy_snapshot {
        out.corner_uvs.insert("uv0".into(), uvs);
    }
    out.validate()?;
    Ok(out)
}
