use crate::{
    CameraDirection, CameraSnapshot, CameraView, CapturePreset, Projection, RenderConfig,
    RenderInstance, RenderScene, Result, VisibilityFilter, failed,
};
use polykeel_core::{Aabb3, DMat4, DVec2, DVec3};

pub(crate) struct Visible<'a> {
    pub instance: &'a RenderInstance,
    pub ghost: Option<f32>,
}

pub(crate) fn draw_list<'a>(
    scene: &'a RenderScene,
    cfg: &RenderConfig,
) -> Result<(Vec<Visible<'a>>, Aabb3)> {
    let mut list = Vec::new();
    let mut frame: Option<Aabb3> = None;
    if let VisibilityFilter::Ghost { context_alpha, .. } = &cfg.visibility
        && !(0.0..=1.0).contains(context_alpha)
    {
        return Err(failed("invalid ghost alpha"));
    }
    for instance in &scene.instances {
        if !instance.visible || instance.mesh.indices.is_empty() {
            continue;
        }
        let matches = |ids: &[String]| {
            ids.iter()
                .any(|id| id == &instance.id || id == instance.part_id.as_str())
        };
        let ghost = match &cfg.visibility {
            VisibilityFilter::Isolate(ids) if !matches(ids) => continue,
            VisibilityFilter::Hide(ids) if matches(ids) => continue,
            VisibilityFilter::Ghost {
                targets,
                context_alpha,
            } if !matches(targets) => {
                if *context_alpha == 0.0 {
                    continue;
                }
                Some(*context_alpha)
            }
            _ => None,
        };
        let b = instance.world_aabb;
        if !b.min.is_finite() || !b.max.is_finite() || !b.max.cmpge(b.min).all() {
            return Err(failed("invalid world bounds"));
        }
        if ghost.is_none() {
            frame = Some(frame.map_or(b, |a| a.union(b)));
        }
        list.push(Visible { instance, ghost });
    }
    if frame.is_none() && cfg.camera.locked.is_none() {
        let mut points = cfg.highlight_vertices.clone();
        for &(a, b) in &cfg.highlight_edges {
            points.extend([a, b]);
        }
        frame = Aabb3::from_points(&points);
        if frame.is_none()
            && matches!(
                cfg.visibility,
                VisibilityFilter::Isolate(_) | VisibilityFilter::Ghost { .. }
            )
        {
            return Err(failed("no visible capture target"));
        }
    }
    Ok((
        list,
        frame.unwrap_or(Aabb3 {
            min: DVec3::splat(-0.5),
            max: DVec3::splat(0.5),
        }),
    ))
}

pub(crate) fn corners(b: Aabb3) -> [DVec3; 8] {
    std::array::from_fn(|i| {
        DVec3::from_array(std::array::from_fn(|k| {
            if i & (1 << k) == 0 {
                b.min[k]
            } else {
                b.max[k]
            }
        }))
    })
}

impl CameraDirection {
    /// Unit direction from the target toward the camera.
    pub fn vector(self) -> Result<DVec3> {
        use CameraDirection::*;
        let v = match self {
            Front => DVec3::Z,
            Back => DVec3::NEG_Z,
            Right => DVec3::NEG_X,
            Left => DVec3::X,
            Top => DVec3::Y,
            Bottom => DVec3::NEG_Y,
            IsoFR => DVec3::new(-1., 0.78, 1.),
            IsoFL => DVec3::new(1., 0.78, 1.),
            IsoBR => DVec3::new(-1., 0.78, -1.),
            IsoBL => DVec3::new(1., 0.78, -1.),
            Custom(v) => v,
        };
        v.try_normalize()
            .ok_or_else(|| failed("invalid camera direction"))
    }
}

impl CameraView {
    /// Directional studio key, fitted once to the same bounds as the camera.
    pub(crate) fn light_matrix(&self, direction: DVec3) -> DMat4 {
        let r = self.frame_bounds.diagonal().max(1e-5) * 0.54;
        let rotation = self.view.inverse();
        let key = rotation.transform_vector3(direction).normalize();
        let up = rotation.transform_vector3(if direction.y.abs() > 0.9999 {
            DVec3::Z
        } else {
            DVec3::Y
        });
        let center = self.frame_bounds.center();
        DMat4::orthographic_rh(-r, r, -r, r, 0.01 * r, 4. * r)
            * DMat4::look_at_rh(center + key * (2. * r), center, up)
    }

    pub(crate) fn vp(&self) -> DMat4 {
        self.projection_matrix * self.view
    }

    pub(crate) fn project(&self, p: DVec3) -> Option<DVec2> {
        let clip = self.vp() * p.extend(1.);
        if clip.w <= 0. || clip.z < 0. || clip.z > clip.w || !clip.is_finite() {
            return None;
        }
        let [_, _, w, h] = self.viewport;
        Some(DVec2::new(
            (1. + clip.x / clip.w) * w as f64 * 0.5,
            (1. - clip.y / clip.w) * h as f64 * 0.5,
        ))
    }

    pub(crate) fn frame_height(&self) -> f64 {
        let distance = if self.projection == Projection::Perspective {
            self.eye.distance(self.target)
        } else {
            1.
        };
        2. * distance / self.projection_matrix.y_axis.y
    }
}

pub(crate) fn snapshot(cfg: &RenderConfig, bounds: Aabb3) -> Result<CameraSnapshot> {
    use CameraDirection::*;
    let spec = &cfg.camera;
    let sheet = cfg.preset == CapturePreset::Sheet4;
    let (w, h) = cfg.preset.dimensions();
    let tiles = if sheet {
        vec![
            (Front, [0, 0, 512, 512]),
            (Right, [512, 0, 512, 512]),
            (Top, [0, 512, 512, 512]),
            (IsoFR, [512, 512, 512, 512]),
        ]
    } else {
        vec![(spec.direction, [0, 0, w, h])]
    };
    if let Some(lock) = &spec.locked {
        if tiles.len() != lock.views.len()
            || !tiles.iter().zip(&lock.views).all(|((_, rect), v)| {
                *rect == v.viewport
                    && v.frame_bounds.diagonal().is_finite()
                    && v.eye.is_finite()
                    && v.target.is_finite()
                    && v.up.is_finite()
                    && v.near > 0.
                    && v.far > v.near
                    && v.far.is_finite()
                    && v.vp().is_finite()
                    && v.projection != Projection::Auto
                    && v.eye != v.target
                    && v.projection_matrix.y_axis.y > 0.
            })
        {
            return Err(failed("invalid or incompatible camera snapshot"));
        }
        return Ok(lock.clone());
    }
    if !(spec.fov_deg > 0. && spec.fov_deg < 180. && spec.padding.is_finite() && spec.padding >= 0.)
        || [spec.distance, spec.ortho_height]
            .into_iter()
            .flatten()
            .any(|n| n <= 0. || !n.is_finite())
    {
        return Err(failed("invalid camera parameters"));
    }
    let frame = cfg.focus.unwrap_or(bounds);
    let target = cfg.target.unwrap_or_else(|| frame.center());
    if !target.is_finite() {
        return Err(failed("invalid view target"));
    }
    let scale = bounds.diagonal().max(1e-5);
    let mut views = Vec::new();
    for (direction, viewport) in tiles {
        let dir = direction.vector()?;
        let up_hint = if dir.y.abs() > 0.9999 {
            -dir.y.signum() * DVec3::Z
        } else {
            DVec3::Y
        };
        let right = up_hint.cross(dir).normalize();
        let up = dir.cross(right);
        let aspect = f64::from(viewport[2]) / f64::from(viewport[3]);
        let fov = spec.fov_deg.to_radians();
        let projection = if sheet || spec.projection == Projection::Auto {
            if dir.abs().max_element() == 1. {
                Projection::Orthographic
            } else {
                Projection::Perspective
            }
        } else {
            spec.projection
        };
        let mut half = scale * 0.001;
        let mut fit = half;
        let depth = corners(bounds)
            .into_iter()
            .map(|p| (p - target).dot(dir).abs())
            .fold(0.0, f64::max);
        let mut frame_depth = 0.0_f64;
        for point in corners(frame) {
            let d = point - target;
            let radius = (d.dot(right).abs() / aspect).max(d.dot(up).abs()) * (1. + spec.padding);
            half = half.max(radius);
            fit = fit.max(d.dot(dir) + radius / (0.5 * fov).tan());
            frame_depth = frame_depth.max(d.dot(dir).abs());
        }
        let distance = spec.distance.unwrap_or_else(|| match projection {
            Projection::Perspective => fit.max(frame_depth + frame.diagonal() * 0.05),
            _ => scale * 1.5,
        });
        let eye = target + distance * dir;
        let near = (distance - depth - scale * 0.5).max(distance * 0.0001);
        let far = distance + depth + scale * 0.5;
        let view = DMat4::look_at_rh(eye, target, up);
        let projection_matrix = match projection {
            Projection::Perspective => DMat4::perspective_rh(fov, aspect, near, far),
            _ => {
                let y = spec.ortho_height.map_or(half, |h| h * 0.5);
                DMat4::orthographic_rh(-y * aspect, y * aspect, -y, y, near, far)
            }
        };
        if !(view.is_finite() && projection_matrix.is_finite() && far > near) {
            return Err(failed("camera out of range"));
        }
        views.push(CameraView {
            frame_bounds: bounds,
            viewport,
            eye,
            target,
            up,
            projection,
            view,
            projection_matrix,
            near,
            far,
        });
    }
    Ok(CameraSnapshot { views })
}
