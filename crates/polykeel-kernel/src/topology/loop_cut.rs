use super::*;
use std::collections::VecDeque;

#[derive(Debug)]
pub struct LoopCut {
    pub mesh: PolyMesh,
    pub closed: bool,
    pub split_faces: usize,
    pub added_vertices: usize,
}

/// Walk opposite edges, never a guessed continuation through an n-gon.
/// Carry the seed direction across the strip so t != 0.5 stays continuous.
pub fn loop_cut(mesh: &PolyMesh, seed: Edge, t: f64, allow_boundary: bool) -> Result<LoopCut> {
    editable(mesh)?;
    if !(0. < t && t < 1.) || seed.0 == seed.1 {
        return Err(Invalid("loop_cut requires a directed edge and 0 < t < 1"));
    }
    let adj = mesh.adjacency()?;
    let mut degree = vec![0u32; mesh.vertices.len()];
    for &(a, b) in adj.incidence.keys() {
        degree[a as usize] += 1;
        degree[b as usize] += 1;
    }
    let mut queue = VecDeque::from([seed]);
    let mut cuts = BTreeMap::<Edge, (u32, u32)>::new();
    let mut faces = BTreeMap::<usize, usize>::new();
    let mut boundary = 0;
    while let Some((a, b)) = queue.pop_front() {
        let key = edge_key(a, b);
        if let Some(&(from, _)) = cuts.get(&key) {
            if from != a {
                return Err(Invalid("loop_cut reverses direction around this strip"));
            }
            continue;
        }
        let incident = adj
            .incidence
            .get(&key)
            .ok_or(Invalid("loop_cut seed is not an edge"))?;
        match incident.len() {
            1 if allow_boundary => boundary += 1,
            1 => {
                return Err(error(
                    Code::InvalidGeometry,
                    format!(
                        "loop_cut reached boundary edge {a}-{b}; set allow_boundary for an open strip"
                    ),
                ));
            }
            2 if adj.half_edges[incident[0]].twin.is_some() => {}
            _ => {
                return Err(error(
                    Code::NonManifold,
                    format!("ambiguous loop_cut at edge {a}-{b}"),
                ));
            }
        }
        for v in [a, b] {
            if degree[v as usize] > 4 {
                return Err(error(
                    Code::InvalidGeometry,
                    format!("loop_cut stopped at pole vertex {v}"),
                ));
            }
        }
        let new =
            u32::try_from(mesh.vertices.len() + cuts.len()).map_err(|_| Invalid("vertex limit"))?;
        cuts.insert(key, (a, new));
        for &index in incident {
            let h = &adj.half_edges[index];
            let vertices = &mesh.faces[h.face].vertices;
            if vertices.len() != 4 {
                return Err(error(
                    Code::InvalidGeometry,
                    format!("loop_cut stopped at non-quad face {}", h.face),
                ));
            }
            if let Some(&corner) = faces.get(&h.face) {
                if corner % 2 != h.corner % 2 {
                    return Err(Invalid("loop_cut strip crosses itself"));
                }
                continue;
            }
            faces.insert(h.face, h.corner);
            let u = vertices[(h.corner + 3) % 4];
            let v = vertices[(h.corner + 2) % 4];
            queue.push_back(if h.vertex == a { (u, v) } else { (v, u) });
        }
    }
    if boundary != 0 && boundary != 2 {
        return Err(Invalid("loop_cut needs a ring or two boundary ends"));
    }
    let mut out = mesh.clone();
    out.vertices
        .resize(mesh.vertices.len() + cuts.len(), DVec3::ZERO);
    for (&(a, b), &(from, id)) in &cuts {
        let s = if from == a { t } else { 1. - t };
        out.vertices[id as usize] = mesh.vertices[a as usize].lerp(mesh.vertices[b as usize], s);
        crate::edit::split_marks(&mut out, (a, b), id);
    }
    for (&fi, &i) in &faces {
        let original = &mesh.faces[fi];
        let mut ring = subset(original, &[]);
        for step in 0..4 {
            let j = (i + step) % 4;
            let next = (j + 1) % 4;
            let (a, b) = (original.vertices[j], original.vertices[next]);
            ring.vertices.push(a);
            let attr = |j: usize| original.corners.get(j).cloned().unwrap_or_default();
            let left = attr(j);
            ring.corners.push(left.clone());
            if step % 2 == 0 {
                let (from, id) = cuts[&edge_key(a, b)];
                let s = if a == from { t } else { 1. - t };
                let right = attr(next);
                if !left.uvs.keys().eq(right.uvs.keys()) {
                    return Err(error(
                        Code::UvRebindRequired,
                        "incomplete UVs across loop_cut",
                    ));
                }
                let mut mid = crate::subdivision::mix(&left, &right, s);
                if let (Some(x), Some(y)) = (left.normal, right.normal) {
                    mid.normal = Some(unit(x.lerp(y, s))?);
                }
                ring.vertices.push(id);
                ring.corners.push(mid);
            }
        }
        // [a, cut_ab, b, c, cut_cd, d] in the original winding.
        out.faces[fi] = subset(&ring, &[0, 1, 4, 5]);
        out.faces.push(subset(&ring, &[1, 2, 3, 4]));
    }
    validate_surface(&out)?;
    Ok(LoopCut {
        mesh: out,
        closed: boundary == 0,
        split_faces: faces.len(),
        added_vertices: cuts.len(),
    })
}
