pub use crate::bevel::{Breakup, bevel, bevel_edges, edge_curve, edge_finish};
pub use crate::edit::{MeshEdit, mesh_edit, poly_build};
use crate::modifiers_hard::geometric_normals;
pub use crate::subdivision::subdivide_catmull_clark;
use crate::*;
use glam::DQuat;
use polykeel_mesh::{Edge, edge_key};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

pub type VertexSet = BTreeSet<u32>;
#[derive(Clone, Copy, Debug)]
pub enum MaskShape {
    Sphere {
        center: DVec3,
        radius: f64,
    },
    Box {
        center: DVec3,
        size: DVec3,
    },
    Capsule {
        start: DVec3,
        end: DVec3,
        radius: f64,
    },
    Plane {
        origin: DVec3,
        normal: DVec3,
    },
}
#[derive(Clone, Copy, Debug)]
pub enum Falloff {
    Linear,
    Smoothstep,
    Constant,
}
impl Falloff {
    fn weight(self, t: f64) -> f64 {
        let t = t.clamp(0., 1.);
        match self {
            Self::Linear => t,
            Self::Smoothstep => t * t * (3. - 2. * t),
            Self::Constant => f64::from(t > 0.),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceMode {
    Euclidean,
    Connected,
    Geodesic,
}
#[derive(Clone, Debug)]
pub struct SpatialFalloffMask {
    pub shape: MaskShape,
    pub falloff: f64,
    pub curve: Falloff,
    pub invert: bool,
    pub distance: DistanceMode,
    pub strength: f64,
    pub preserve: VertexSet,
}
fn neighbors(m: &PolyMesh) -> Result<Vec<Vec<u32>>> {
    let mut adj = vec![vec![]; m.vertices.len()];
    for &(a, b) in m.adjacency()?.incidence.keys().chain(&m.loose_edges) {
        adj[a as usize].push(b);
        adj[b as usize].push(a);
    }
    Ok(adj)
}
fn components(m: &PolyMesh, preserve: &VertexSet) -> Result<Vec<usize>> {
    let adj = neighbors(m)?;
    let mut roots = vec![usize::MAX; adj.len()];
    for i in 0..adj.len() {
        if preserve.contains(&(i as u32)) || roots[i] != usize::MAX {
            continue;
        }
        let mut queue = vec![i];
        roots[i] = i;
        while let Some(j) = queue.pop() {
            for &k in &adj[j] {
                if roots[k as usize] == usize::MAX && !preserve.contains(&k) {
                    roots[k as usize] = i;
                    queue.push(k as usize);
                }
            }
        }
    }
    Ok(roots)
}
impl SpatialFalloffMask {
    fn weight(&self, d: f64) -> f64 {
        let w = if d <= 0. {
            1.
        } else if d >= self.falloff {
            0.
        } else {
            self.curve.weight(1. - d / self.falloff)
        };
        self.strength * if self.invert { 1. - w } else { w }
    }
    /// Connected masks extend only over components containing a core sample.
    pub fn weights(&self, m: &PolyMesh) -> Result<Vec<f64>> {
        if self.distance == DistanceMode::Geodesic {
            return Err(Invalid("geodesic requires soft_move seeds"));
        }
        match self.shape {
            MaskShape::Sphere { radius, .. } | MaskShape::Capsule { radius, .. } => {
                positive(&[radius])?
            }
            MaskShape::Box { size, .. } => positive(&size.to_array())?,
            MaskShape::Plane { normal, .. } => {
                unit(normal)?;
            }
        }
        if self.falloff < 0. || !self.falloff.is_finite() || !(0.0..=1.).contains(&self.strength) {
            return Err(Invalid("invalid falloff"));
        }
        let mut distances = vec![];
        for &p in &m.vertices {
            let d = match self.shape {
                MaskShape::Sphere { center, radius } => p.distance(center) - radius,
                MaskShape::Box { center, size } => {
                    let q = (p - center).abs() - size * 0.5;
                    q.max(DVec3::ZERO).length() + q.max_element().min(0.)
                }
                MaskShape::Capsule { start, end, radius } => {
                    let v = end - start;
                    let t = if v == DVec3::ZERO {
                        0.
                    } else {
                        ((p - start).dot(v) / v.length_squared()).clamp(0., 1.)
                    };
                    p.distance(start + t * v) - radius
                }
                MaskShape::Plane { origin, normal } => (p - origin).dot(unit(normal)?),
            };
            if !d.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            distances.push(d);
        }
        let connected = self.distance == DistanceMode::Connected;
        let roots = if connected {
            components(m, &self.preserve)?
        } else {
            vec![0; m.vertices.len()]
        };
        let selected: BTreeSet<_> = if connected {
            distances
                .iter()
                .enumerate()
                .filter(|(_, d)| **d <= 0.)
                .map(|(i, _)| roots[i])
                .collect()
        } else {
            BTreeSet::new()
        };
        Ok(distances
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                if self.preserve.contains(&(i as u32)) {
                    return 0.;
                }
                if connected && !selected.contains(&roots[i]) {
                    return if self.invert { self.strength } else { 0. };
                }
                self.weight(d)
            })
            .collect())
    }
}
fn weights(m: &PolyMesh, mask: Option<&SpatialFalloffMask>) -> Result<Vec<f64>> {
    if let Some(mask) = mask {
        mask.weights(m)
    } else {
        Ok(vec![1.; m.vertices.len()])
    }
}
fn deformed(m: &PolyMesh, v: Vec<DVec3>) -> Result<PolyMesh> {
    if v.iter().any(|p| !p.is_finite()) {
        return Err(PolykeelError::NonFinite);
    }
    let mut out = m.clone();
    for f in &mut out.faces {
        if f.vertices
            .iter()
            .any(|&i| v[i as usize] != m.vertices[i as usize])
        {
            normal(&v, &f.vertices)?;
            for c in &mut f.corners {
                c.normal = None;
            }
        }
    }
    out.vertices = v;
    Ok(out)
}
#[allow(clippy::too_many_arguments)]
pub fn soft_move(
    m: &PolyMesh,
    seeds: &[u32],
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    pivot: DVec3,
    radius: f64,
    falloff: Falloff,
    connected: bool,
    preserve: &VertexSet,
) -> Result<PolyMesh> {
    positive(&[radius])?;
    // Legacy calls use a point core and taper over the whole radius.
    soft_move_masked(
        m,
        seeds,
        translation,
        rotation,
        scale,
        pivot,
        &SpatialFalloffMask {
            shape: MaskShape::Sphere {
                center: pivot,
                radius: 0.,
            },
            falloff: radius,
            curve: falloff,
            distance: if connected {
                DistanceMode::Connected
            } else {
                DistanceMode::Euclidean
            },
            invert: false,
            strength: 1.,
            preserve: preserve.clone(),
        },
    )
}
pub fn soft_move_masked(
    m: &PolyMesh,
    seeds: &[u32],
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    pivot: DVec3,
    mask: &SpatialFalloffMask,
) -> Result<PolyMesh> {
    soft_move_scaled(
        m,
        seeds,
        translation,
        rotation,
        scale,
        pivot,
        mask,
        DVec3::ONE,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn soft_move_scaled(
    m: &PolyMesh,
    seeds: &[u32],
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    pivot: DVec3,
    mask: &SpatialFalloffMask,
    edge_scale: DVec3,
) -> Result<PolyMesh> {
    let MaskShape::Sphere { radius, .. } = mask.shape else {
        return Err(Invalid("expected spherical soft move mask"));
    };
    if radius < 0.
        || !radius.is_finite()
        || mask.falloff < 0.
        || !mask.falloff.is_finite()
        || !(0.0..=1.).contains(&mask.strength)
    {
        return Err(Invalid("invalid soft move mask"));
    }
    if seeds.is_empty()
        || !rotation.is_normalized()
        || scale.min_element() <= 0.
        || !scale.is_finite()
        || !translation.is_finite()
        || !pivot.is_finite()
    {
        return Err(Invalid("invalid proportional transform"));
    }
    let seeds: VertexSet = seeds.iter().copied().collect();
    let mut pts = m.vertices.clone();
    for (i, w) in influence(MoveSurface::Scene(m), &seeds, mask, radius, edge_scale)? {
        let p = &mut pts[i as usize];
        *p = proportional_point(*p, translation, rotation, scale, pivot, w);
    }
    deformed(m, pts)
}

pub fn smooth_shading(m: &PolyMesh) -> Result<PolyMesh> {
    let mut out = m.clone();
    out.compute_vertex_normals()?;
    Ok(out)
}
pub fn weighted_normals(m: &PolyMesh) -> Result<PolyMesh> {
    let mut out = m.clone();
    out.compute_weighted_normals()?;
    Ok(out)
}
pub fn sharp_edges(m: &PolyMesh, angle_deg: f64) -> Result<BTreeSet<Edge>> {
    if !(0.0..=180.).contains(&angle_deg) {
        return Err(Invalid("invalid face angle"));
    }
    let adj = m.adjacency()?;
    let normals = m
        .faces
        .iter()
        .map(|f| normal(&m.vertices, &f.vertices))
        .collect::<Result<Vec<_>>>()?;
    let mut sharp = BTreeSet::new();
    for (edge, hs) in adj.incidence {
        if let [a, b] = hs[..]
            && normals[adj.half_edges[a].face].dot(normals[adj.half_edges[b].face])
                <= angle_deg.to_radians().cos() + 1e-12
        {
            sharp.insert(edge);
        }
    }
    Ok(sharp)
}
pub fn auto_smooth(m: &PolyMesh, angle_deg: f64) -> Result<PolyMesh> {
    let mut out = m.clone();
    out.hard_edges.extend(sharp_edges(m, angle_deg)?);
    out.compute_vertex_normals()?;
    out.hard_edges.clone_from(&m.hard_edges);
    Ok(out)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FairMethod {
    Laplacian,
    Taubin,
}
pub fn fair_mesh(
    m: &PolyMesh,
    method: FairMethod,
    iterations: usize,
    strength: f64,
    mask: Option<&SpatialFalloffMask>,
    preserve: &VertexSet,
) -> Result<PolyMesh> {
    if !(0.0..=1.).contains(&strength) {
        return Err(Invalid("invalid fair strength"));
    }
    let adj = neighbors(m)?;
    let mut w = weights(m, mask)?;
    for &i in preserve {
        *w.get_mut(i as usize)
            .ok_or(Invalid("invalid protected vertex"))? = 0.;
    }
    let mut a = m.vertices.clone();
    let mut b = a.clone();
    let steps = [strength, -strength / (1. - 0.1 * strength)];
    for _ in 0..iterations {
        for &lambda in &steps[..1 + usize::from(method == FairMethod::Taubin)] {
            for (i, dst) in b.iter_mut().enumerate() {
                if w[i] == 0. || adj[i].is_empty() {
                    continue;
                }
                let avg =
                    adj[i].iter().map(|&j| a[j as usize]).sum::<DVec3>() / adj[i].len() as f64;
                *dst = a[i] + (avg - a[i]) * (lambda * w[i]);
            }
            std::mem::swap(&mut a, &mut b);
        }
    }
    deformed(m, a)
}
pub(crate) fn value_noise(p: DVec3, seed: u64) -> f64 {
    let base = p.floor();
    let f = p - base;
    let f = f * f * (3. - 2. * f);
    let mut sum = 0.;
    for i in 0..8 {
        let offset = DVec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, (i >> 2) as f64);
        let mut h = seed;
        for k in (base + offset).as_i64vec3().to_array() {
            h = (h ^ k as u64).wrapping_mul(0x9e3779b97f4a7c15);
            h ^= h >> 29;
        }
        let w = DVec3::ONE - (f - offset).abs();
        sum += (2. * h as f64 / u64::MAX as f64 - 1.) * w.x * w.y * w.z;
    }
    sum
}
/// None displaces along the angle-weighted geometric normal.
pub fn displace_mesh(
    m: &PolyMesh,
    amplitude: f64,
    frequency: f64,
    seed: u64,
    mask: Option<&SpatialFalloffMask>,
    direction: Option<DVec3>,
) -> Result<PolyMesh> {
    positive(&[frequency])?;
    m.adjacency()?;
    let w = weights(m, mask)?;
    let dirs = if let Some(d) = direction {
        vec![unit(d)?; m.vertices.len()]
    } else {
        geometric_normals(m)?
    };
    let v = m
        .vertices
        .par_iter()
        .enumerate()
        .map(|(i, &p)| {
            if w[i] == 0. {
                p
            } else {
                p + dirs[i] * (w[i] * amplitude * value_noise(p * frequency, seed))
            }
        })
        .collect();
    deformed(m, v)
}

#[derive(Clone, Debug, Default)]
pub struct WeldStats {
    pub merged_vertices: usize,
    pub max_displacement: f64,
    pub removed_faces: usize,
    pub removed_unused: usize,
    pub preserved_seams: usize,
}
pub(crate) fn representatives(
    pts: &[DVec3],
    distance: f64,
    eligible: impl Fn(u32) -> bool,
    compatible: impl Fn(u32, u32) -> bool,
) -> Result<(Vec<u32>, WeldStats)> {
    if !distance.is_finite() || distance < 0. || pts.iter().any(|p| !p.is_finite()) {
        return Err(Invalid("invalid weld distance or point"));
    }
    let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut ids = Vec::with_capacity(pts.len());
    let mut stats = WeldStats::default();
    let r = i64::from(distance > 0.);
    for (i, &p) in pts.iter().enumerate() {
        let i = i as u32;
        if !eligible(i) {
            ids.push(i);
            continue;
        }
        let cell = if distance == 0. {
            p.to_array()
                .map(|x| if x == 0. { 0 } else { x.to_bits() as i64 })
        } else {
            ((p - pts[0]) / distance).floor().as_i64vec3().to_array()
        };
        let mut best = (distance * distance, i);
        for x in -r..=r {
            for y in -r..=r {
                for z in -r..=r {
                    let key = [
                        cell[0].saturating_add(x),
                        cell[1].saturating_add(y),
                        cell[2].saturating_add(z),
                    ];
                    if let Some(bucket) = grid.get(&key) {
                        for &j in bucket {
                            let d = pts[j as usize].distance_squared(p);
                            if (d, j) < best && compatible(i, j) {
                                best = (d, j);
                            }
                        }
                    }
                }
            }
        }
        if best.1 == i {
            grid.entry(cell).or_default().push(i);
        } else {
            stats.merged_vertices += 1;
            stats.max_displacement = stats.max_displacement.max(best.0.sqrt());
        }
        ids.push(best.1);
    }
    Ok((ids, stats))
}
pub fn weld_vertices(
    m: &PolyMesh,
    distance: f64,
    boundary_only: bool,
    preserve_seams: bool,
) -> Result<(PolyMesh, WeldStats)> {
    let (out, stats, _) = weld_compatible(m, distance, boundary_only, preserve_seams, |_, _| true)?;
    Ok((out, stats))
}

pub(crate) fn weld_compatible(
    m: &PolyMesh,
    distance: f64,
    boundary_only: bool,
    preserve_seams: bool,
    compatible: impl Fn(u32, u32) -> bool,
) -> Result<(PolyMesh, WeldStats, Vec<u32>)> {
    let adj = m.adjacency()?;
    let boundary: VertexSet = adj
        .incidence
        .iter()
        .filter(|(_, h)| h.len() == 1)
        .flat_map(|(&(a, b), _)| [a, b])
        .collect();
    let mut protect = VertexSet::new();
    let mut attributes = vec![None; m.vertices.len()];
    if preserve_seams {
        for &(a, b) in m
            .uv_seams
            .iter()
            .chain(&m.hard_edges)
            .chain(m.edge_creases.keys())
        {
            protect.extend([a, b]);
        }
        for f in &m.faces {
            for (k, &i) in f.vertices.iter().enumerate() {
                let slot = &mut attributes[i as usize];
                let attr = (&f.material_slot, f.corners.get(k).map(|c| &c.uvs));
                if slot.is_some_and(|prev| prev != attr) {
                    protect.insert(i);
                }
                *slot = Some(attr);
            }
        }
    }
    let (mut ids, mut stats) = representatives(
        &m.vertices,
        distance,
        |i| (!boundary_only || boundary.contains(&i)) && !protect.contains(&i),
        |a, b| {
            compatible(a, b)
                && (!preserve_seams || attributes[a as usize] == attributes[b as usize])
        },
    )?;
    stats.preserved_seams = if preserve_seams { m.uv_seams.len() } else { 0 };
    if stats.merged_vertices == 0 {
        return Ok((m.clone(), stats, ids));
    }
    editable(m)?;
    let mut out = PolyMesh {
        anchors: m.anchors.clone(),
        ..Default::default()
    };
    for i in 0..ids.len() {
        if ids[i] as usize == i {
            ids[i] = out.vertices.len() as u32;
            out.vertices.push(m.vertices[i]);
        } else {
            ids[i] = ids[ids[i] as usize];
        }
    }
    for &(a, b) in &m.loose_edges {
        if a >= b || b as usize >= ids.len() {
            return Err(Invalid("invalid loose edge"));
        }
        let e = edge_key(ids[a as usize], ids[b as usize]);
        if e.0 != e.1 {
            out.loose_edges.insert(e);
        }
    }
    for f in &m.faces {
        let mut indices = vec![];
        for (i, &id) in f.vertices.iter().enumerate() {
            if indices
                .last()
                .is_none_or(|&prev: &usize| ids[f.vertices[prev] as usize] != ids[id as usize])
            {
                indices.push(i);
            }
        }
        if indices.len() > 1
            && ids[f.vertices[*indices.last().unwrap()] as usize] == ids[f.vertices[0] as usize]
        {
            indices.pop();
        }
        if indices.len() < 3 {
            stats.removed_faces += 1;
            continue;
        }
        let mut g = subset(f, &indices);
        for i in &mut g.vertices {
            *i = ids[*i as usize];
        }
        if g.vertices.iter().collect::<BTreeSet<_>>().len() != g.vertices.len() {
            return Err(error(Code::NonManifold, "pinched weld"));
        }
        if normal(&out.vertices, &g.vertices).is_err() {
            stats.removed_faces += 1;
            continue;
        }
        if !out.loose_edges.is_empty() {
            for e in polykeel_mesh::loop_edges(&g.vertices) {
                out.loose_edges.remove(&e);
            }
        }
        out.faces.push(g);
    }
    let remap = |&(a, b): &Edge| edge_key(ids[a as usize], ids[b as usize]);
    if m.uv_seams
        .iter()
        .chain(&m.hard_edges)
        .chain(m.edge_creases.keys())
        .any(|&(a, b)| a as usize >= ids.len() || b as usize >= ids.len())
    {
        return Err(Invalid("invalid weld edge attribute"));
    }
    out.uv_seams = m
        .uv_seams
        .iter()
        .map(remap)
        .filter(|(a, b)| a != b)
        .collect();
    out.hard_edges = m
        .hard_edges
        .iter()
        .map(remap)
        .filter(|(a, b)| a != b)
        .collect();
    for (edge, &s) in &m.edge_creases {
        let (a, b) = remap(edge);
        if a != b {
            let value = out.edge_creases.entry((a, b)).or_default();
            *value = value.max(s);
        }
    }
    let stats_after = surface_trimesh(&out)?.check_manifold_stats()?;
    if stats_after.non_manifold_edges
        + stats_after.non_manifold_vertices
        + stats_after.inconsistent_winding
        > 0
    {
        return Err(error(Code::NonManifold, "invalid weld fan"));
    }
    Ok((out, stats, ids))
}

fn proportional_point(
    p: DVec3,
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    pivot: DVec3,
    w: f64,
) -> DVec3 {
    pivot
        + DQuat::IDENTITY.slerp(rotation, w) * (DVec3::ONE.lerp(scale, w) * (p - pivot))
        + w * translation
}

/// Use resident component labels and journal only affected positions. A regular grid
/// bounds the nearest-seed search to cells that can contribute to the falloff.
pub fn soft_move_indexed(
    m: &mut polykeel_mesh::EditableMesh<'_>,
    seeds: &VertexSet,
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    pivot: DVec3,
    mask: &SpatialFalloffMask,
) -> Result<()> {
    let MaskShape::Sphere { radius, .. } = mask.shape else {
        return Err(Invalid("soft_move needs a radius"));
    };
    let span = radius + mask.falloff;
    if radius <= 0.
        || mask.falloff < 0.
        || !(0.0..=1.).contains(&mask.strength)
        || seeds.is_empty()
        || !span.is_finite()
        || !mask.preserve.is_empty()
        || mask.invert
        || !rotation.is_normalized()
        || !pivot.is_finite()
        || !translation.is_finite()
        || !scale.is_finite()
        || scale.min_element() <= 0.
    {
        return Err(Invalid("invalid indexed soft_move"));
    }
    let mut moves = Vec::new();
    for (i, w) in influence(MoveSurface::Indexed(m), seeds, mask, radius, DVec3::ONE)? {
        let p = m.point(i).unwrap();
        let position = proportional_point(p, translation, rotation, scale, pivot, w);
        if position != p {
            moves.push(MeshEdit::MoveVertex {
                vertex: i,
                position,
            });
        }
    }
    if moves.is_empty() {
        return Ok(());
    }
    crate::apply_local_edits(m, &moves)
}

// A one-off scene already owns its vertex array. Avoid rebuilding a resident
// mesh, copying face data or constructing an extra spatial index for it.
#[derive(Clone, Copy)]
enum MoveSurface<'a> {
    Scene(&'a PolyMesh),
    Indexed(&'a polykeel_mesh::EditableMesh<'a>),
}
impl MoveSurface<'_> {
    fn point(self, i: u32) -> Option<DVec3> {
        match self {
            Self::Scene(m) => m.vertices.get(i as usize).copied(),
            Self::Indexed(m) => m.point(i),
        }
    }
}

/// Multi-source Dijkstra. Only adjacent corners form edges, never polygon diagonals.
/// Nonnegative finite distances have the same order as their IEEE-754 bit patterns.
fn edge_distances(
    m: MoveSurface<'_>,
    seeds: &VertexSet,
    locked: &VertexSet,
    limit: f64,
    scale: DVec3,
) -> Result<Vec<(u32, f64)>> {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let graph = match m {
        MoveSurface::Scene(poly) => neighbors(poly)?,
        MoveSurface::Indexed(_) => Vec::new(),
    };
    let mut best = HashMap::new();
    let mut heap = BinaryHeap::new();
    for &i in seeds {
        m.point(i).ok_or(Invalid("unknown geodesic seed"))?;
        if !locked.contains(&i) {
            best.insert(i, 0.);
            heap.push(Reverse((0u64, i)));
        }
    }
    let mut reached = vec![];
    while let Some(Reverse((bits, i))) = heap.pop() {
        let distance = f64::from_bits(bits);
        if best[&i] != distance {
            continue;
        }
        reached.push((i, distance));
        let point = m.point(i).unwrap();
        let mut visit = |j: u32| {
            if locked.contains(&j) || best.get(&j).is_some_and(|&d| d <= distance) {
                return;
            }
            let next = distance + ((point - m.point(j).unwrap()) * scale).length();
            if next <= limit && best.get(&j).is_none_or(|&d| next < d) {
                best.insert(j, next);
                heap.push(Reverse((next.to_bits(), j)));
            }
        };
        let MoveSurface::Indexed(m) = m else {
            for &j in &graph[i as usize] {
                visit(j);
            }
            continue;
        };
        for &f in m.incident_faces(i) {
            let vs = m.face_vertices(f).ok_or(Invalid("missing incident face"))?;
            let k = vs
                .iter()
                .position(|&j| j == i)
                .ok_or(Invalid("invalid incidence"))?;
            visit(vs[(k + 1) % vs.len()]);
            visit(vs[(k + vs.len() - 1) % vs.len()]);
        }
        for &j in m.loose_edges().neighbors(i) {
            visit(j);
        }
    }
    Ok(reached)
}
fn influence(
    m: MoveSurface<'_>,
    seeds: &VertexSet,
    mask: &SpatialFalloffMask,
    radius: f64,
    edge_scale: DVec3,
) -> Result<Vec<(u32, f64)>> {
    let span = radius + mask.falloff;
    if !span.is_finite() {
        return Err(Invalid("invalid influence range"));
    }
    if mask.distance == DistanceMode::Geodesic {
        if mask.invert {
            return Err(Invalid("cannot invert a bounded edge search"));
        }
        return Ok(edge_distances(m, seeds, &mask.preserve, span, edge_scale)?
            .into_iter()
            .filter_map(|(i, d)| {
                let w = mask.weight(d - radius);
                (w > 0.).then_some((i, w))
            })
            .collect());
    }
    let span = span.max(f64::MIN_POSITIVE);
    let cell = |p: DVec3| (p / span).floor().as_i64vec3().to_array();
    let roots = match m {
        MoveSurface::Scene(poly) if mask.distance == DistanceMode::Connected => {
            components(poly, &mask.preserve)?
        }
        MoveSurface::Scene(poly) => {
            poly.adjacency()?;
            Vec::new()
        }
        MoveSurface::Indexed(_) => Vec::new(),
    };
    let root = |i| match m {
        _ if mask.distance != DistanceMode::Connected => Ok(0),
        MoveSurface::Scene(_) => Ok(roots[i as usize] as u32),
        MoveSurface::Indexed(m) => m.island(i),
    };
    let mut grid = HashMap::<_, Vec<DVec3>>::new();
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = -min;
    for &i in seeds {
        let p = m.point(i).ok_or(Invalid("unknown soft_move seed"))?;
        if mask.preserve.contains(&i) {
            continue;
        }
        min = min.min(p);
        max = max.max(p);
        grid.entry((root(i)?, cell(p))).or_default().push(p);
    }
    // Use the resident tree, including moved and newly added vertices.
    // For broad edits avoid allocating another mesh-sized index list.
    if grid.is_empty() {
        return Ok(vec![]);
    }
    let bounds = polykeel_core::Aabb3 {
        min: min - DVec3::splat(span),
        max: max + DVec3::splat(span),
    };
    let ids: Box<dyn Iterator<Item = u32> + '_> = match m {
        MoveSurface::Scene(poly) => Box::new(0..poly.vertices.len() as u32),
        MoveSurface::Indexed(m) => match m.candidates(bounds, true, 65536) {
            Some(v) => Box::new(v.into_iter()),
            None => Box::new(m.vertex_ids()),
        },
    };
    let seeded: BTreeSet<_> = if mask.invert {
        grid.keys().map(|k| k.0).collect()
    } else {
        BTreeSet::new()
    };
    let mut moves = Vec::new();
    for i in ids {
        if mask.preserve.contains(&i) {
            continue;
        }
        let p = m.point(i).unwrap();
        if !mask.invert && (!p.cmpge(bounds.min).all() || !p.cmple(bounds.max).all()) {
            continue;
        }
        let [x, y, z] = cell(p);
        let island = root(i)?;
        if mask.invert && !seeded.contains(&island) {
            continue;
        }
        let mut d2 = if seeds.contains(&i) {
            0.
        } else {
            f64::INFINITY
        };
        if d2 > 0. {
            'search: for a in x.saturating_sub(1)..=x.saturating_add(1) {
                for b in y.saturating_sub(1)..=y.saturating_add(1) {
                    for c in z.saturating_sub(1)..=z.saturating_add(1) {
                        if let Some(points) = grid.get(&(island, [a, b, c])) {
                            for &q in points {
                                d2 = d2.min(p.distance_squared(q));
                                if d2 <= radius * radius {
                                    break 'search;
                                }
                            }
                        }
                    }
                }
            }
        }
        let w = mask.weight(d2.sqrt() - radius);
        if w > 0. {
            moves.push((i, w));
        }
    }
    Ok(moves)
}
