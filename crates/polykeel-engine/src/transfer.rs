//! Nearest-surface attribute transfer. Geometry and topology stay fixed.
use super::*;
use polykeel_mesh::CornerAttr;

pub struct Options<'a> {
    pub max_distance: f64,
    pub normals: bool,
    pub channels: &'a [String],
    pub materials: bool,
}

/// A point strictly within each receiving polygon, including concave n-gons.
/// The largest world triangle owns the material sample (first on ties).
fn material_samples(mesh: &PolyMesh, world: DMat4) -> Result<Vec<DVec3>> {
    let tri = k::surface_trimesh(mesh)?;
    let mut samples = vec![(0., DVec3::ZERO); mesh.faces.len()];
    for (indices, source) in tri.indices.iter().zip(tri.sources) {
        let [a, b, c] = indices.map(|i| world.transform_point3(tri.positions[i as usize]));
        let area = (b - a).cross(c - a).length_squared();
        let sample = &mut samples[source.face as usize];
        if area > sample.0 {
            *sample = (area, (a + b + c) / 3.);
        }
    }
    Ok(samples.into_iter().map(|(_, point)| point).collect())
}

pub fn apply(
    mesh: &mut PolyMesh,
    pose: Transform3,
    source: &PlacedPart,
    options: Options<'_>,
) -> Result<EditEffect> {
    let source_id = &source.key.part_id;
    let world = pose.matrix()?;
    let source_world = source.matrix();
    let source_normal = source_world.inverse().transpose();
    let to_local = world.transpose();
    let streams = options
        .channels
        .iter()
        .map(|channel| {
            if mesh.external_uvs.contains_key(channel) {
                return Err(error(
                    DiagnosticCode::UvRebindRequired,
                    format!("cannot overwrite attached channel {channel}"),
                ));
            }
            let values = source.mesh.corner_uvs.get(channel).ok_or_else(|| {
                error(
                    DiagnosticCode::UvRebindRequired,
                    format!("source {source_id} has no UV channel {channel}"),
                )
            })?;
            Ok((channel, values))
        })
        .collect::<Result<Vec<_>>>()?;
    let samples = options
        .materials
        .then(|| material_samples(mesh, world))
        .transpose()?;
    let mut out = mesh.clone();
    let mut corners = 0;
    let mut max_hit_distance = 0f64;
    for (fi, face) in out.faces.iter_mut().enumerate() {
        let points = face
            .vertices
            .iter()
            .map(|&i| world.transform_point3(mesh.vertices[i as usize]))
            .collect::<Vec<_>>();
        let area: DVec3 = points[1..]
            .windows(2)
            .map(|p| (p[0] - points[0]).cross(p[1] - points[0]))
            .sum();
        let normal = area
            .try_normalize()
            .ok_or_else(|| invalid(format!("zero area on receiver face {fi}")))?
            * world.determinant().signum();
        let mut nearest = |point, inside, corner: Option<usize>| {
            let hit = source
                .blas
                .closest_surface(source_world, point, normal, inside, options.max_distance)
                .ok_or_else(|| {
                    let at =
                        corner.map_or(" material sample".to_owned(), |i| format!(" corner {i}"));
                    error(
                        DiagnosticCode::AttachmentUnresolved,
                        format!(
                            "transfer_surface missed face {fi}{at} on {source_id} within {} m",
                            options.max_distance
                        ),
                    )
                })?;
            max_hit_distance = max_hit_distance.max(hit.distance);
            Ok::<_, PolykeelError>(hit)
        };
        if let Some(centers) = &samples {
            let c = centers[fi];
            let hit = nearest(c, c, None)?;
            face.material_slot = source
                .mesh
                .face_materials
                .get(hit.triangle)
                .unwrap_or(&source.material_slot)
                .clone();
        }
        let n = points.len();
        face.corners.resize_with(n, CornerAttr::default);
        for (i, corner) in face.corners.iter_mut().enumerate() {
            let p = points[i];
            let inside = p.lerp((points[(i + n - 1) % n] + points[(i + 1) % n]) * 0.5, 1e-4);
            let hit = nearest(p, inside, Some(i))?;
            let j = hit.triangle * 3;
            let w = hit.barycentric;
            if options.normals {
                let mut sum = DVec3::ZERO;
                for index in 0..3 {
                    let normal = if let Some(&local) = source.mesh.corner_normals.get(j + index) {
                        source_normal
                            .transform_vector3(local)
                            .try_normalize()
                            .ok_or_else(|| invalid("invalid source normal"))?
                    } else {
                        hit.normal
                    };
                    sum += normal * w[index];
                }
                corner.normal = Some(
                    to_local
                        .transform_vector3(sum)
                        .try_normalize()
                        .ok_or_else(|| {
                            invalid(format!("ambiguous normal at face {fi} corner {i}"))
                        })?,
                );
            }
            for &(channel, uv) in &streams {
                let value = w.x * uv[j] + w.y * uv[j + 1] + w.z * uv[j + 2];
                corner.uvs.insert(channel.clone(), value);
            }
            corners += 1;
        }
    }
    *mesh = out;
    Ok(EditEffect::TransferSurface {
        corners,
        faces: mesh.faces.len(),
        max_hit_distance,
    })
}
