//! Topology-preserving changes to an existing polygon mesh.
use crate::*;
use polykeel_core::Transform3;

/// Refresh smooth corners across hard-edge fans. Implicit flat corners stay
/// implicit, so the surface tessellator supplies the new geometric normal.
pub(crate) fn reposition(mesh: &PolyMesh, positions: Vec<DVec3>) -> Result<PolyMesh> {
    let mut out = mesh.clone();
    if positions == mesh.vertices {
        return Ok(out);
    }
    out.vertices = positions;
    out.refresh_moved_normals(&mesh.vertices)?;
    // Reject collapsed or invalid output before it can enter a modifier cache.
    surface_trimesh(&out)?;
    Ok(out)
}

/// Deform over a signed local axis interval measured from a pivot. The near
/// section is fixed and the far section follows the final frame and scale.
#[derive(Clone, Copy, Debug)]
pub enum AxisDeform {
    Bend { angle_deg: f64, toward: DVec3 },
    Taper { end_scale: f64 },
    Twist { angle_deg: f64 },
}

pub fn deform_axis(
    mesh: &PolyMesh,
    axis: DVec3,
    pivot: DVec3,
    [start, end]: [f64; 2],
    mode: AxisDeform,
) -> Result<PolyMesh> {
    use AxisDeform::*;
    use glam::DQuat;
    let axis = unit(axis)?;
    let length = end - start;
    if !pivot.is_finite() || !length.is_finite() || length <= 0. {
        return Err(Invalid("expected finite pivot and increasing interval"));
    }
    let mut bend_axis = DVec3::ZERO;
    let angle = match mode {
        Bend { angle_deg, toward } => {
            let n = unit(toward)?;
            if n.dot(axis).abs() > 1e-10 {
                return Err(Invalid("bend toward must be perpendicular to axis"));
            }
            bend_axis = unit(axis.cross(n))?;
            angle_deg.to_radians()
        }
        Twist { angle_deg } => angle_deg.to_radians(),
        Taper { end_scale } => {
            if !end_scale.is_finite() || end_scale <= 0. {
                return Err(Invalid("taper needs a positive end_scale"));
            }
            end_scale - 1.
        }
    };
    if !angle.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if angle == 0. {
        return Ok(mesh.clone());
    }
    let mut points = Vec::with_capacity(mesh.vertices.len());
    for (index, &p) in mesh.vertices.iter().enumerate() {
        let relative = p - pivot;
        let height = relative.dot(axis);
        if height <= start {
            points.push(p);
            continue;
        }
        let offset = relative - height * axis;
        let d = (height - start).min(length);
        let theta = angle * (d / length);
        let q = match mode {
            Taper { .. } => p + theta * offset,
            Twist { .. } => pivot + height * axis + DQuat::from_axis_angle(axis, theta) * offset,
            Bend { .. } => {
                let toward = bend_axis.cross(axis);
                if offset.dot(toward) * angle >= length {
                    return Err(error(
                        Code::InvalidGeometry,
                        format!("bend folds the section at vertex {index}; increase the radius"),
                    ));
                }
                // Integrate the tangent. The half-angle form avoids cancellation
                // in (1 - cos(theta)) / theta on a nearly straight rail.
                let half = theta * 0.5;
                let sinc = if half == 0. { 1. } else { half.sin() / half };
                let center =
                    pivot + start * axis + d * sinc * (half.cos() * axis + half.sin() * toward);
                let overhang = (height - end).max(0.);
                center + DQuat::from_axis_angle(bend_axis, theta) * (offset + overhang * axis)
            }
        };
        if !q.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        points.push(q);
    }
    reposition(mesh, points)
}

/// Cast from each selected vertex in world space. The caller supplies a
/// filtered ray query returning (world hit, world normal). No partial mutation
/// is visible on a miss. Return the new mesh and the number of kept misses.
pub fn project_vertices(
    mesh: &PolyMesh,
    selected: &[u32],
    transform: Transform3,
    normal_offset: f64,
    keep_on_miss: bool,
    cast: impl Fn(DVec3) -> Option<(DVec3, DVec3)>,
) -> Result<(PolyMesh, usize)> {
    if !normal_offset.is_finite() {
        return Err(Invalid("non-finite normal offset"));
    }
    let world = transform.matrix()?;
    let local = world.inverse();
    let mut positions = mesh.vertices.clone();
    let mut kept = 0;
    for &i in selected {
        let &p = mesh
            .vertices
            .get(i as usize)
            .ok_or(Invalid("invalid projection vertex"))?;
        if let Some((hit, normal)) = cast(world.transform_point3(p)) {
            positions[i as usize] = local.transform_point3(hit + normal_offset * unit(normal)?);
        } else if keep_on_miss {
            kept += 1;
        } else {
            return Err(error(
                Code::AttachmentUnresolved,
                format!("project_vertices missed vertex {i}"),
            ));
        }
    }
    Ok((reposition(mesh, positions)?, kept))
}
