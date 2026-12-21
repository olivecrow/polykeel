use crate::*;
use polykeel_mesh::{Edge, edge_key};

pub(crate) fn mix(a: &CornerAttr, b: &CornerAttr, t: f64) -> CornerAttr {
    let mut out = a.clone();
    for (name, v) in &mut out.uvs {
        if let Some(&other) = b.uvs.get(name) {
            *v = v.lerp(other, t);
        }
    }
    out.normal = None;
    if let (Some(x), Some(y)) = (a.color, b.color) {
        out.color = Some(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t as f32));
    }
    out
}
fn decay(s: f64) -> f64 {
    if s >= 10. { s } else { (s - 1.).max(0.) }
}

/// Face-varying values must never be averaged across a seam.
pub(crate) fn center_corner(corners: &[CornerAttr]) -> CornerAttr {
    let mut result = corners.first().cloned().unwrap_or_default();
    for (i, c) in corners.iter().enumerate().skip(1) {
        result = mix(&result, c, 1. / (i + 1) as f64);
    }
    result
}
/// Use one shared edge point per parent edge, even across a zero-weight
/// selection boundary. None selects the full smooth stencil.
pub fn subdivide_catmull_clark(
    m: &PolyMesh,
    levels: usize,
    edge_creases: &BTreeMap<Edge, f64>,
    local_weights: Option<&[f64]>,
    boundary_preserve: bool,
) -> Result<PolyMesh> {
    if levels == 0 {
        return Ok(m.clone());
    }
    if levels > 10 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "too many subdivision levels",
        ));
    }
    // After the first level every face is a quad. Check the final count
    // before allocating adjacency or producing any intermediate levels.
    let first: usize = m.faces.iter().map(|f| f.vertices.len()).sum();
    budget(first, 4usize.pow(levels as u32 - 1))?;
    let mut weights = local_weights.map_or_else(|| vec![1.; m.vertices.len()], |w| w.to_vec());
    if weights.len() != m.vertices.len() || weights.iter().any(|x| !(0.0..=1.).contains(x)) {
        return Err(Invalid("invalid subdivision mask"));
    }
    let mut input = m.clone();
    derive_corners(&mut input)?;
    for (&(a, b), &s) in edge_creases {
        input.edge_creases.insert(edge_key(a, b), s);
    }
    for _ in 0..levels {
        let adj = input.adjacency()?;
        budget(adj.half_edges.len(), 1)?;
        if input.edge_creases.iter().any(|(e, &s)| {
            s.is_nan()
                || s < 0.
                || (!adj.incidence.contains_key(e) && !input.loose_edges.contains(e))
        }) {
            return Err(Invalid("invalid crease"));
        }
        let old = &input.vertices;
        let mut result = PolyMesh {
            vertices: old.clone(),
            anchors: m.anchors.clone(),
            loose_edges: input.loose_edges.clone(),
            ..Default::default()
        };
        for &key in &input.loose_edges {
            if input.hard_edges.contains(&key) {
                result.hard_edges.insert(key);
            }
            if input.uv_seams.contains(&key) {
                result.uv_seams.insert(key);
            }
            if let Some(&value) = input.edge_creases.get(&key) {
                result.edge_creases.insert(key, value);
            }
        }
        let mut face_sum = vec![DVec3::ZERO; old.len()];
        let mut midpoint_sum = face_sum.clone();
        let mut degree = vec![0; old.len()];
        let mut hard = vec![vec![]; old.len()];
        let mut pinned = vec![false; old.len()];
        for f in &input.faces {
            let n = f.vertices.len() as f64;
            let center = f.vertices.iter().map(|&i| old[i as usize]).sum::<DVec3>() / n;
            result.vertices.push(center);
            let w = f.vertices.iter().map(|&i| weights[i as usize]).sum::<f64>() / n;
            weights.push(w);
            for &i in &f.vertices {
                face_sum[i as usize] += center;
            }
        }
        let mut mids = BTreeMap::new();
        for (&edge, hs) in &adj.incidence {
            let (a, b) = edge;
            let boundary = hs.len() == 1;
            if !boundary && adj.half_edges[hs[0]].twin.is_none() {
                return Err(error(Code::NonManifold, "invalid subdivision edge"));
            }
            let raw = input.edge_creases.get(&edge).copied().unwrap_or(0.);
            let sharp = if boundary { 10. } else { raw };
            let mid = (old[a as usize] + old[b as usize]) * 0.5;
            let id = result.vertices.len() as u32;
            mids.insert(edge, id);
            let w = (weights[a as usize] + weights[b as usize]) * 0.5;
            weights.push(w);
            let smooth = if boundary {
                mid
            } else {
                let [p, q] =
                    [hs[0], hs[1]].map(|h| result.vertices[old.len() + adj.half_edges[h].face]);
                (2. * mid + p + q) * 0.25
            };
            result
                .vertices
                .push(mid.lerp(smooth, w * (1. - sharp.min(1.))));
            for (i, j) in [(a, b), (b, a)] {
                let child = edge_key(i, id);
                if decay(raw) > 0. {
                    result.edge_creases.insert(child, decay(raw));
                }
                if input.uv_seams.contains(&edge) {
                    result.uv_seams.insert(child);
                }
                if input.hard_edges.contains(&edge) {
                    result.hard_edges.insert(child);
                }
                let k = i as usize;
                pinned[k] |= boundary && boundary_preserve;
                midpoint_sum[k] += mid;
                degree[k] += 1;
                if sharp > 0. {
                    hard[k].push((j as usize, sharp));
                }
            }
        }
        for (i, &p) in old.iter().enumerate() {
            if pinned[i] || weights[i] == 0. || degree[i] == 0 {
                continue;
            }
            let n = degree[i] as f64;
            let smooth = ((face_sum[i] + 2. * midpoint_sum[i]) / n + (n - 3.) * p) / n;
            let rule = |child: bool| {
                let mut active = hard[i]
                    .iter()
                    .filter(|(_, s)| !child || decay(*s) > 0.)
                    .map(|(j, _)| old[*j]);
                match (active.next(), active.next(), active.next()) {
                    (Some(a), Some(b), None) => (6. * p + a + b) * 0.125,
                    (_, _, Some(_)) => p,
                    _ => smooth,
                }
            };
            let (sum, count) = hard[i]
                .iter()
                .filter(|(_, s)| *s <= 1.)
                .fold((0., 0), |(v, n), (_, s)| (v + s, n + 1));
            let target = if count == 0 {
                rule(false)
            } else {
                rule(true).lerp(rule(false), sum / count as f64)
            };
            result.vertices[i] = p.lerp(target, weights[i]);
        }
        result.faces.reserve(adj.half_edges.len());
        for (fi, f) in input.faces.iter().enumerate() {
            let center = (old.len() + fi) as u32;
            let n = f.vertices.len();
            let attr = center_corner(&f.corners);
            for i in 0..n {
                let (prev, next) = ((i + n - 1) % n, (i + 1) % n);
                let a = f.vertices[i];
                let edge = |j: usize| mids[&edge_key(a, f.vertices[j])];
                let corners = if f.corners.is_empty() {
                    vec![]
                } else {
                    let mut c = f.corners[i].clone();
                    c.normal = None;
                    vec![
                        c.clone(),
                        mix(&c, &f.corners[next], 0.5),
                        attr.clone(),
                        mix(&c, &f.corners[prev], 0.5),
                    ]
                };
                result.faces.push(PolyFace {
                    vertices: vec![a, edge(next), center, edge(prev)],
                    corners,
                    ..f.clone()
                });
            }
        }
        input = result;
    }
    Ok(input)
}
