//! Arc-length lookup for rigid placements and mesh sections, independent of sweep tessellation.
use super::*;
use glam::DMat3;
use serde::Serialize;

#[derive(Clone, Copy)]
struct ArcOptions {
    closed: bool,
    tension: f64,
    tolerance: f64,
    frame: Option<FrameMode>,
    forward: DVec3,
    up: DVec3,
}

const MAX_PIECES: usize = 4096;
const MAX_PLACEMENTS: usize = 65_536;

#[derive(Clone, Copy, Debug)]
pub enum PathDistribution {
    Spacing(f64),
    Count(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct PathSampling {
    pub distribution: PathDistribution,
    pub closed: bool,
    pub tension: f64,
    pub tolerance: f64,
    pub frame: Option<FrameMode>,
    pub forward: DVec3,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PathPlacement {
    pub distance: f64,
    pub position: DVec3,
    /// Absolute orientation. None inherits the source rotation.
    pub rotation_xyzw: Option<DQuat>,
}

fn undefined(index: usize) -> PolykeelError {
    error(
        Code::SweepDegenerateTangent,
        format!("segment {index}: undefined or reversed direction"),
    )
}

fn project(v: DVec3, mode: Option<FrameMode>) -> DVec3 {
    if mode == Some(FrameMode::Upright) {
        v.with_y(0.)
    } else {
        v
    }
}

#[derive(Clone, Copy)]
enum Span {
    Line(DVec3, DVec3),
    Cubic([DVec3; 4]),
}
impl Span {
    // Invert chord projection to account for nonuniform speed even on a line.
    fn parameter(self, fraction: f64, tolerance: f64, index: usize) -> Result<f64> {
        let Self::Cubic([a, b, c, d]) = self else {
            return Ok(fraction);
        };
        if fraction == 0. || fraction == 1. {
            return Ok(fraction);
        }
        let chord = a.distance(d);
        let axis = (d - a) / chord;
        let (u, v) = ((b - a).dot(axis), (c - a).dot(axis));
        let target = fraction * chord;
        let mut low = 0.;
        let mut high = 1.;
        let mut t = fraction;
        for _ in 0..56 {
            let s = 1. - t;
            let x = t * (3. * s * (s * u + t * v) + t * t * chord);
            if (x - target).abs() <= (tolerance * 0.5).min(1e-10 * chord) {
                return Ok(t);
            }
            if x < target {
                low = t;
            } else {
                high = t;
            }
            t = (low + high) * 0.5;
        }
        Err(error(
            Code::ResourceBudgetExceeded,
            format!("segment {index}: tolerance {tolerance} m unmet at inversion cap"),
        ))
    }

    fn at(self, t: f64) -> (DVec3, DVec3) {
        match self {
            Self::Line(a, b) => (a.lerp(b, t), b - a),
            Self::Cubic(c) => bezier(c, t),
        }
    }
}

struct Piece {
    index: usize,
    span: Span,
    end: f64,
}

#[derive(Default)]
struct ArcTable {
    pieces: Vec<Piece>,
    length: f64,
    compensation: f64,
}
impl ArcTable {
    fn append(&mut self, index: usize, span: Span, length: f64) -> Result<()> {
        // Compensated summation keeps exact decimal steps at long-path ends.
        let corrected = length - self.compensation;
        let end = self.length + corrected;
        if !end.is_finite() || length <= 0. || end <= self.length {
            return Err(error(
                Code::InvalidGeometry,
                format!("segment {index}: zero or invalid length"),
            ));
        }
        self.compensation = (end - self.length) - corrected;
        self.pieces.push(Piece { index, span, end });
        self.length = end;
        Ok(())
    }

    fn cubic(
        &mut self,
        index: usize,
        controls: [DVec3; 4],
        options: &ArcOptions,
        budget: f64,
        depth: u32,
    ) -> Result<()> {
        let [a, b, c, d] = controls;
        let chord = a.distance(d);
        let polygon = a.distance(b) + b.distance(c) + c.distance(d);
        if options.frame.is_some() && depth > 0 && self.length + polygon == self.length {
            return Err(undefined(index));
        }
        if !polygon.is_finite() || polygon == 0. {
            return Err(error(
                Code::InvalidGeometry,
                format!("segment {index}: zero or invalid length"),
            ));
        }
        // The derivative is a quadratic Bezier. A common open half-space for
        // its end vectors and a nonnegative middle projection excludes a cusp
        // (or a vertical heading) even between requested placements.
        let regular = if options.frame.is_some() {
            let direction = project(d - a, options.frame);
            let start = project(b - a, options.frame);
            let end = project(d - c, options.frame);
            if start == DVec3::ZERO || end == DVec3::ZERO {
                return Err(undefined(index));
            }
            start.dot(direction) > 0. && (c - b).dot(direction) >= 0. && end.dot(direction) > 0.
        } else {
            true
        };
        if depth == 32 && !regular {
            return Err(undefined(index));
        }
        if self.pieces.len() == MAX_PIECES || depth == 32 {
            return Err(error(
                Code::ResourceBudgetExceeded,
                format!(
                    "segment {index}: tolerance {} m unmet at subdivision cap ({MAX_PIECES} pieces, depth 32)",
                    options.tolerance
                ),
            ));
        }
        if regular && chord > 0. && polygon - chord <= budget {
            // Three-point Gauss-Legendre on speed. Clamp the estimate to the
            // geometric bounds used for the error proof, regardless of quadrature.
            let (u, v, w) = (b - a, c - b, d - c);
            let speed = |t| u.lerp(v, t).lerp(v.lerp(w, t), t).length() * 3.;
            let h = 0.15_f64.sqrt();
            let length = (5. * (speed(0.5 - h) + speed(0.5 + h)) + 8. * speed(0.5)) / 18.;
            return self.append(
                index,
                Span::Cubic(controls),
                length.clamp(chord, polygon.max(chord)),
            );
        }
        let (ab, bc, cd) = (a.lerp(b, 0.5), b.lerp(c, 0.5), c.lerp(d, 0.5));
        let (l, r) = (ab.lerp(bc, 0.5), bc.lerp(cd, 0.5));
        let mid = l.lerp(r, 0.5);
        for half in [[a, ab, l, mid], [mid, r, cd, d]] {
            self.cubic(index, half, options, budget * 0.5, depth + 1)?;
        }
        Ok(())
    }

    fn distances(&self, options: &PathSampling) -> Result<Vec<f64>> {
        let total = self.length;
        let (n, step, include_end) = match options.distribution {
            PathDistribution::Count(n) if n > 0 => {
                let intervals = if options.closed { n } else { (n - 1).max(1) };
                (n, total / intervals as f64, !options.closed && n > 1)
            }
            PathDistribution::Spacing(step) if step.is_finite() && step > 0. => {
                let ratio = total / step;
                let nearest = ratio.round();
                // Only roundoff can bring the last multiple onto the endpoint.
                let exact =
                    nearest >= 1. && (nearest * step - total).abs() <= 16. * f64::EPSILON * total;
                let n = if exact {
                    if options.closed {
                        nearest
                    } else {
                        nearest + 1.
                    }
                } else {
                    ratio.floor() + 1.
                };
                (n as usize, step, exact && !options.closed)
            }
            _ => return Err(Invalid("expected positive spacing or count")),
        };
        if n > MAX_PLACEMENTS {
            return Err(error(
                Code::ResourceBudgetExceeded,
                "more than 65536 placements",
            ));
        }
        Ok((0..n)
            .map(|i| {
                if include_end && i + 1 == n {
                    total
                } else {
                    i as f64 * step
                }
            })
            .collect())
    }

    fn place(&self, options: &ArcOptions, distances: &[f64]) -> Result<Vec<PathPlacement>> {
        let mut out = Vec::with_capacity(distances.len());
        let forward = options.forward;
        if ![DVec3::X, DVec3::Y, DVec3::Z].contains(&forward.abs())
            || (options.frame == Some(FrameMode::Upright) && forward.y != 0.)
        {
            return Err(Invalid(
                "expected a named forward axis perpendicular to up in upright mode",
            ));
        }
        let local = if forward == DVec3::NEG_Z {
            DQuat::from_rotation_y(std::f64::consts::PI)
        } else {
            DQuat::from_rotation_arc(forward, DVec3::Z)
        };
        // Transport along the table so roll stays stable when placements skip bends.
        let mut previous: Option<Frame> = None;
        let mut start = 0.;
        let direction = |v, index| {
            project(v, options.frame)
                .try_normalize()
                .ok_or_else(|| undefined(index))
        };
        for piece in &self.pieces {
            let from = if let Some(mode) = options.frame {
                let (origin, v) = piece.span.at(0.);
                let mut t = direction(v, piece.index)?;
                let incoming = if let Some(last) = previous {
                    Some(last.tangent)
                } else if options.closed {
                    let last = self.pieces.last().unwrap();
                    Some(direction(last.span.at(1.).1, last.index)?)
                } else {
                    None
                };
                if let Some(before) = incoming {
                    t += before;
                    if t.length_squared() < 1e-10 {
                        return Err(undefined(piece.index));
                    }
                    t = t.normalize();
                }
                Some(path_frame(origin, t, mode, options.up, previous.as_ref())?)
            } else {
                None
            };
            let frame_at = |position, v| -> Result<Option<Frame>> {
                options
                    .frame
                    .map(|mode| {
                        path_frame(
                            position,
                            direction(v, piece.index)?,
                            mode,
                            options.up,
                            from.as_ref(),
                        )
                    })
                    .transpose()
            };
            while let Some(&distance) = distances.get(out.len()) {
                // At a joint the next span owns the bisector, including the closed seam.
                let eps = 16. * f64::EPSILON * piece.end;
                if piece.end < self.length && distance >= piece.end - eps {
                    break;
                }
                let at_joint = (distance - start).abs() <= 16. * f64::EPSILON * start;
                let fraction = if at_joint {
                    0.
                } else {
                    (distance - start) / (piece.end - start)
                };
                let t = piece
                    .span
                    .parameter(fraction, options.tolerance, piece.index)?;
                let (position, v) = piece.span.at(t);
                let frame = if at_joint {
                    from
                } else {
                    frame_at(position, v)?
                };
                let rotation_xyzw = frame.map(|f| {
                    let basis = DMat3::from_cols(f.u, f.v, f.tangent);
                    (DQuat::from_mat3(&basis) * local).normalize()
                });
                out.push(PathPlacement {
                    distance,
                    position,
                    rotation_xyzw,
                });
            }
            let (position, v) = piece.span.at(1.);
            previous = frame_at(position, v)?;
            start = piece.end;
        }
        Ok(out)
    }
}

impl CurvePath {
    /// World-space placement records. A closed polyline gets its closing edge
    /// once, a closed Catmull–Rom wraps its controls, and a closed cubic must
    /// have coincident endpoints.
    pub fn sample_by_distance(&self, options: PathSampling) -> Result<Vec<PathPlacement>> {
        let arc = ArcOptions {
            closed: options.closed,
            tension: options.tension,
            tolerance: options.tolerance,
            frame: options.frame,
            forward: options.forward,
            up: DVec3::Y,
        };
        let table = self.arc_table(&arc)?;
        table.place(&arc, &table.distances(&options)?)
    }

    fn arc_table(&self, options: &ArcOptions) -> Result<ArcTable> {
        if !options.tolerance.is_finite() || options.tolerance <= 0. {
            return Err(Invalid("tolerance must be finite and positive"));
        }
        if !(0.0..=1.0).contains(&options.tension) {
            return Err(Invalid("tension must be between 0 and 1"));
        }
        let closed = options.closed;
        let mut table = ArcTable::default();
        // At any prefix, length error is at most the sum of (polygon - chord)
        // gaps. This includes the current leaf: arc minus chord projection is
        // between zero and that leaf's gap. Allow one budget for this prefix,
        // one for count-mode total length, and half the tolerance for inversion.
        let budget = options.tolerance * 0.25;
        match self {
            Self::CubicBezier(c) => {
                if closed && c[0] != c[3] {
                    return Err(Invalid("closed cubic needs matching endpoints"));
                }
                table.cubic(0, *c, options, budget, 0)?;
            }
            Self::Polyline(points) | Self::CatmullRom(points) => {
                let mut p = points.as_slice();
                if closed && p.len() > 1 && p.first() == p.last() {
                    p = &p[..p.len() - 1];
                }
                let catmull = matches!(self, Self::CatmullRom(_));
                let minimum = if catmull || closed { 3 } else { 2 };
                if p.len() < minimum {
                    return Err(Invalid("insufficient control points"));
                }
                let n = if closed { p.len() } else { p.len() - 1 };
                segments(n, 1)?;
                if catmull {
                    for (i, c) in catmull_cubics(p, closed, options.tension).enumerate() {
                        table.cubic(i, c, options, budget / n as f64, 0)?;
                    }
                } else {
                    for i in 0..n {
                        let (a, b) = (p[i], p[(i + 1) % p.len()]);
                        table.append(i, Span::Line(a, b), a.distance(b))?;
                    }
                }
            }
        }
        Ok(table)
    }

    /// Fit the signed local axis interval onto the full open path. Parallel
    /// transport is evaluated once per distinct section, in distance order.
    /// No subdivision, welding or resampling of the mesh takes place.
    pub fn deform(
        &self,
        mesh: &PolyMesh,
        axis: DVec3,
        [lo, hi]: [f64; 2],
        tension: f64,
        tolerance: f64,
    ) -> Result<PolyMesh> {
        if !(hi - lo).is_finite() || hi <= lo {
            return Err(Invalid("curve_deform needs an increasing source interval"));
        }
        let options = ArcOptions {
            closed: false,
            tension,
            tolerance,
            frame: Some(FrameMode::Bishop),
            forward: axis,
            // Also keep identity for a straight path along a vertical source axis.
            up: if axis.y == 0. {
                DVec3::Y
            } else {
                -axis.y * DVec3::Z
            },
        };
        let table = self.arc_table(&options)?;
        let eps = 32. * f64::EPSILON * lo.abs().max(hi.abs()).max(1.);
        let mut order = Vec::with_capacity(mesh.vertices.len());
        for (i, p) in mesh.vertices.iter().enumerate() {
            let s = p.dot(axis);
            if !p.is_finite() || !s.is_finite() || s < lo - eps || s > hi + eps {
                return Err(error(
                    Code::InvalidGeometry,
                    format!("vertex {i} outside source interval"),
                ));
            }
            order.push((s, i));
        }
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let sections = || order.chunk_by(|a, b| a.0 == b.0);
        let distances: Vec<_> = sections()
            .map(|section| ((section[0].0 - lo) / (hi - lo)).clamp(0., 1.) * table.length)
            .collect();
        let placements = table.place(&options, &distances)?;
        let bent = match self {
            Self::Polyline(p) => p
                .windows(3)
                .filter(|w| (w[1] - w[0]).normalize().dot((w[2] - w[1]).normalize()) < 1. - 1e-10)
                .count(),
            _ => {
                let first = table.pieces[0].span.at(0.).1.normalize();
                usize::from(table.pieces.iter().any(|piece| {
                    [0., 0.5, 1.]
                        .iter()
                        .any(|&t| first.dot(piece.span.at(t).1.normalize()) < 1. - 1e-10)
                }))
            }
        };
        if distances.len() < 2 + bent {
            return Err(Invalid(
                "add longitudinal source segments before curve_deform",
            ));
        }
        let mut positions = mesh.vertices.clone();
        for (section, placement) in sections().zip(placements) {
            let rotation = placement
                .rotation_xyzw
                .ok_or(Invalid("missing path frame"))?;
            for &(s, i) in section {
                let transverse = mesh.vertices[i] - s * axis;
                positions[i] = placement.position + rotation * transverse;
            }
        }
        crate::deform::reposition(mesh, positions)
    }
}
