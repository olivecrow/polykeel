use crate::{Result, planar::*};
use polykeel_core::{Aabb3, DVec3, DiagnosticCode, PolykeelError::InvalidGeometry};
use polykeel_mesh::Profile2D;
use polykeel_spatial::{PlacedPart, clip_polygon, triangle_normal};

#[derive(Debug, Clone)]
pub struct FloorGap {
    pub code: DiagnosticCode,
    pub area: f64,
    pub bounds: Aabb3,
    pub witness: DVec3,
    /// World-space exterior followed by any islands of valid coverage.
    pub contours: Vec<Vec<DVec3>>,
}

/// Expected profile coordinates are world XZ. Holes are intentional openings.
pub fn check_floor_gap<'a>(
    expected: &Profile2D,
    height: f64,
    max_gap: f64,
    parts: impl IntoIterator<Item = &'a PlacedPart>,
) -> Result<Vec<FloorGap>> {
    expected.validate()?;
    if !height.is_finite() || !max_gap.is_finite() || max_gap < 0. {
        return Err(InvalidGeometry("invalid floor height or tolerance"));
    }
    let design: Shape = std::iter::once(&expected.outer)
        .chain(&expected.holes)
        .map(|ring| ring.iter().map(|v| v.to_array()).collect())
        .collect();
    let mut cover = Vec::new();
    for part in parts {
        if part.world_aabb.max.y < height - max_gap || part.world_aabb.min.y > height + max_gap {
            continue;
        }
        for tri in part.triangles().filter(|&t| triangle_normal(t).y > 1e-9) {
            let pts = clip_polygon(&tri, |p| p.y - height + max_gap);
            let pts = clip_polygon(&pts, |p| height + max_gap - p.y);
            push_xz(&mut cover, &pts);
        }
    }
    // NonZero on uniformly wound cover triangles performs their union in this overlay.
    let mut gaps = Vec::new();
    for shape in difference(&design, &cover) {
        let area = area(std::slice::from_ref(&shape));
        if area <= 0. {
            continue;
        }
        let p = samples(&shape)
            .into_iter()
            .next()
            .ok_or(InvalidGeometry("missing floor gap interior"))?;
        let contours: Vec<Vec<_>> = shape
            .iter()
            .map(|ring| {
                ring.iter()
                    .map(|&[x, z]| DVec3::new(x, height, z))
                    .collect()
            })
            .collect();
        gaps.push(FloorGap {
            code: DiagnosticCode::FloorGap,
            area,
            bounds: Aabb3::from_points(&contours[0]).unwrap(),
            witness: DVec3::new(p.x, height, p.y),
            contours,
        });
    }
    Ok(gaps)
}
