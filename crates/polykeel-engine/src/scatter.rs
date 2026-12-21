//! Area-weighted placement over a single evaluated surface in world metres.
use super::*;
use std::collections::HashMap;

const MAX_COUNT: usize = 65_536;
const MAX_ATTEMPTS: usize = MAX_COUNT * 32;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterRequest {
    pub part: String,
    pub faces: Option<SelectorAst>,
    pub count: Option<usize>,
    pub density: Option<f64>,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub min_distance: f64,
    pub align_normal: Option<bool>,
    pub scale: Option<[f64; 2]>,
    pub rotation_deg: Option<[f64; 2]>,
    pub max_attempts: Option<usize>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SurfacePlacement {
    pub position: DVec3,
    pub rotation_xyzw: DQuat,
    pub scale: f64,
    pub face: u32,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ScatterResult {
    pub placements: Vec<SurfacePlacement>,
    pub area_m2: f64,
    pub requested: usize,
    pub attempts: usize,
    pub shortfall: usize,
}

// Fixed SplitMix64 sequence, independent of platform hash seeds or traversal order.
struct Samples(u64);
impl Samples {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, [a, b]: [f64; 2]) -> f64 {
        a + (b - a) * self.unit()
    }
}

#[derive(Default)]
struct Separation(HashMap<[i64; 3], Vec<DVec3>>);
impl Separation {
    fn insert(&mut self, p: DVec3, spacing: f64) -> Result<bool> {
        if spacing == 0. {
            return Ok(true);
        }
        let grid = p / spacing;
        if !grid.is_finite() || grid.abs().max_element() >= (1u64 << 52) as f64 {
            return Err(invalid(
                "min_distance too small for the surface coordinates",
            ));
        }
        let [x, y, z] = grid.floor().to_array().map(|s| s as i64);
        // One hash grid spans every selected triangle, including adjacent faces.
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                for k in z - 1..=z + 1 {
                    if self
                        .0
                        .get(&[i, j, k])
                        .is_some_and(|bucket| bucket.iter().any(|&q| p.distance(q) < spacing))
                    {
                        return Ok(false);
                    }
                }
            }
        }
        self.0.entry([x, y, z]).or_default().push(p);
        Ok(true)
    }
}

impl Session {
    pub fn scatter_surface(&mut self, req: ScatterRequest) -> Result<ScatterResult> {
        let scale = req.scale.unwrap_or([1., 1.]);
        let rotation = req.rotation_deg.unwrap_or([0., 0.]);
        if [scale, rotation]
            .iter()
            .any(|[a, b]| a > b || !(b - a).is_finite())
            || scale[0] <= 0.
            || !req.min_distance.is_finite()
            || req.min_distance < 0.
            || req
                .max_attempts
                .is_some_and(|v| !(1..=MAX_ATTEMPTS).contains(&v))
        {
            return Err(invalid(
                "expected ordered rotation and positive scale ranges, nonnegative min_distance and 1..2097152 attempts",
            ));
        }
        self.ensure()?;
        let world = self.world()?;
        let part = world.part(&req.part)?;
        let target = world.placed(part);
        let selected = req
            .faces
            .map(|ast| selector::selected_faces(world, part, &ast))
            .transpose()?
            .map(|ids| ids.into_iter().collect::<BTreeSet<_>>());
        let mut area = 0.;
        let mut triangles = Vec::new();
        if part.mesh.sources.len() != part.mesh.indices.len() {
            return Err(invalid(
                "scatter_surface requires polygon face correspondence",
            ));
        }
        for (i, source) in part.mesh.sources.iter().enumerate() {
            if selected.as_ref().is_some_and(|s| !s.contains(&source.face)) {
                continue;
            }
            let [a, b, c] = target.world_triangle(i);
            let weight = (b - a).cross(c - a).length() * 0.5;
            if weight <= 0. || !weight.is_finite() {
                return Err(invalid(format!(
                    "invalid scatter triangle {i} on {}",
                    req.part
                )));
            }
            area += weight;
            triangles.push((area, i, source.face));
        }
        if area <= 0. || !area.is_finite() {
            return Err(invalid("no usable surface area on selected faces"));
        }
        let requested = match (req.count, req.density) {
            (Some(n), None) if n > 0 => n,
            (None, Some(d)) if d.is_finite() && d > 0. => (area * d).round() as usize,
            _ => {
                return Err(invalid(
                    "supply exactly one positive count or density per square metre",
                ));
            }
        };
        if requested > MAX_COUNT {
            return Err(error(
                DiagnosticCode::ResourceBudgetExceeded,
                "scatter_surface exceeds 65536 placements",
            ));
        }
        let limit = req.max_attempts.unwrap_or(requested * 32);
        let mut rng = Samples(req.seed);
        let mut points = Separation::default();
        let mut placements = Vec::with_capacity(requested);
        let mut attempts = 0;
        while placements.len() < requested && attempts < limit {
            attempts += 1;
            let q = rng.unit() * area;
            let index = triangles
                .partition_point(|(end, _, _)| *end <= q)
                .min(triangles.len() - 1);
            let (_, i, face) = triangles[index];
            let [a, b, c] = target.world_triangle(i);
            let t = rng.unit().sqrt();
            let position = a.lerp(b.lerp(c, rng.unit()), t);
            if !points.insert(position, req.min_distance)? {
                continue;
            }
            let tilt = if req.align_normal.unwrap_or(true) {
                let n = (b - a).cross(c - a).normalize();
                let cross = DVec3::Y.cross(n);
                DQuat::from_axis_angle(
                    cross.try_normalize().unwrap_or(DVec3::X),
                    cross.length().atan2(n.y),
                )
            } else {
                DQuat::IDENTITY
            };
            let yaw = DQuat::from_rotation_y(rng.range(rotation).to_radians());
            placements.push(SurfacePlacement {
                position,
                rotation_xyzw: (tilt * yaw).normalize(),
                scale: rng.range(scale),
                face,
            });
        }
        Ok(ScatterResult {
            requested,
            attempts,
            area_m2: area,
            shortfall: requested - placements.len(),
            placements,
        })
    }
}
