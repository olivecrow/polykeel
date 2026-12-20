use crate::smooth_edit::sharp_edges;
use crate::*;
use polykeel_mesh::{Edge, edge_key};
use std::collections::BTreeSet;
#[derive(Clone, Copy, Debug)]
pub struct Breakup {
    pub amplitude: f64,
    pub scale: f64,
    pub seed: u64,
}

pub fn edge_finish(
    m: &PolyMesh,
    angle_deg: f64,
    width: f64,
    steps: usize,
    weighted: bool,
    breakup: Option<Breakup>,
) -> Result<PolyMesh> {
    if width == 0. && weighted {
        return weighted_normals(m);
    }
    let selected = sharp_edges(m, angle_deg)?;
    let (out, _) = bevel(m, &selected, width, steps, 1., breakup, false)?;
    if weighted {
        weighted_normals(&out)
    } else {
        Ok(out)
    }
}
pub fn bevel_edges(
    m: &PolyMesh,
    selected: &BTreeSet<Edge>,
    width: f64,
    steps: usize,
) -> Result<PolyMesh> {
    edge_curve(m, selected, width, steps, 1.)
}
pub fn edge_curve(
    m: &PolyMesh,
    selected: &BTreeSet<Edge>,
    width: f64,
    steps: usize,
    profile: f64,
) -> Result<PolyMesh> {
    bevel(m, selected, width, steps, profile, None, false).map(|(mesh, _)| mesh)
}
fn width_error() -> PolykeelError {
    error(Code::ChamferWidthExceeded, "bevel consumes incident edge")
}

// Treat triangles sharing a plane as a single fan at a vertex. Intersect
// its two offset boundary lines once, independent of the internal diagonals.
fn corner_offsets(
    m: &PolyMesh,
    hs: &[polykeel_mesh::HalfEdge],
    normals: &[DVec3],
    selected: &BTreeSet<Edge>,
) -> Result<Vec<DVec3>> {
    let mut previous = vec![0; hs.len()];
    for (i, h) in hs.iter().enumerate() {
        if h.twin.is_none() {
            return Err(Invalid("bevel requires closed manifold fans"));
        }
        previous[h.next] = i;
    }
    let internal = |i: usize| {
        let h = &hs[i];
        normals[h.face].dot(normals[hs[h.twin.unwrap()].face]) > 1. - 1e-12
            && !selected.contains(&edge_key(h.vertex, hs[h.next].vertex))
    };
    let mut offsets = vec![DVec3::ZERO; hs.len()];
    for (start, h) in hs.iter().enumerate() {
        if internal(previous[start]) {
            continue;
        }
        let mut end = start;
        while internal(end) {
            end = hs[hs[end].twin.unwrap()].next;
        }
        let a = hs[previous[start]].vertex;
        let b = h.vertex;
        let c = hs[hs[end].next].vertex;
        let w1 = f64::from(selected.contains(&edge_key(a, b)));
        let w2 = f64::from(selected.contains(&edge_key(b, c)));
        if w1 + w2 == 0. {
            continue;
        }
        let p = m.vertices[b as usize];
        let u = unit(p - m.vertices[a as usize])?;
        let v = unit(m.vertices[c as usize] - p)?;
        let n = normals[h.face];
        let det = u.cross(v).dot(n);
        let delta = if det.abs() > 1e-8 {
            (w1 * v - w2 * u) / det
        } else if u.dot(v) > 0. && w1 == w2 {
            n.cross(v) * w1
        } else {
            return Err(Invalid("inconsistent straight bevel corner"));
        };
        let mut i = start;
        loop {
            offsets[i] = delta;
            if i == end {
                break;
            }
            i = hs[hs[i].twin.unwrap()].next;
        }
    }
    // On a slanted rim the two incident wall planes trim their common
    // unselected edge by different amounts. Move the entire planar fan to
    // the farther trim, otherwise the end face gains a collinear sliver.
    for (i, h) in hs.iter().enumerate() {
        let twin = h.twin.unwrap();
        if i > twin || internal(i) || selected.contains(&edge_key(h.vertex, hs[h.next].vertex)) {
            continue;
        }
        for (left, right) in [(i, hs[twin].next), (twin, h.next)] {
            if offsets[left].dot(offsets[right]) <= 0. || offsets[left] == offsets[right] {
                continue;
            }
            let delta = if offsets[left].length_squared() > offsets[right].length_squared() {
                offsets[left]
            } else {
                offsets[right]
            };
            let mut j = left;
            offsets[j] = delta;
            while internal(previous[j]) {
                j = hs[previous[j]].twin.unwrap();
                offsets[j] = delta;
            }
            j = right;
            offsets[j] = delta;
            while internal(j) {
                j = hs[hs[j].twin.unwrap()].next;
                offsets[j] = delta;
            }
        }
    }
    Ok(offsets)
}

// Adjacent rails share a width. Bound the travel of each miter by its
// incident edges and its clearance to the opposite sides of the polygon.
fn chain_widths(
    m: &PolyMesh,
    hs: &[polykeel_mesh::HalfEdge],
    selected: &BTreeSet<Edge>,
    offsets: &[DVec3],
    width: f64,
    clamp: bool,
) -> (Vec<f64>, Vec<f64>) {
    let mut widths = vec![width; m.vertices.len()];
    if !clamp {
        return (widths, vec![width]);
    }
    let point = |i: u32| m.vertices[i as usize];
    for (h, offset) in hs.iter().zip(offsets) {
        let speed = offset.length();
        if speed == 0. {
            continue;
        }
        let p = point(h.vertex);
        let face = &m.faces[h.face].vertices;
        let limit = &mut widths[h.vertex as usize];
        for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
            let d = point(b) - point(a);
            let distance = if a == h.vertex || b == h.vertex {
                d.length()
            } else {
                let v = p - point(a);
                (v - d * (v.dot(d) / d.length_squared()).clamp(0., 1.)).length()
            };
            *limit = limit.min(0.45 * distance / speed);
        }
    }
    let mut links = BTreeMap::<u32, Vec<u32>>::new();
    for &(a, b) in selected {
        links.entry(a).or_default().push(b);
        links.entry(b).or_default().push(a);
    }
    let mut applied = vec![];
    while let Some(&start) = links.keys().next() {
        let mut stack = vec![start];
        let mut chain = vec![];
        let mut limit = width;
        while let Some(i) = stack.pop() {
            if let Some(next) = links.remove(&i) {
                stack.extend(next);
                limit = limit.min(widths[i as usize]);
                chain.push(i);
            }
        }
        for i in chain {
            widths[i as usize] = limit;
        }
        applied.push(limit);
    }
    (widths, applied)
}

pub fn bevel(
    m: &PolyMesh,
    selected: &BTreeSet<Edge>,
    width: f64,
    steps: usize,
    profile: f64,
    breakup: Option<Breakup>,
    clamp_overlap: bool,
) -> Result<(PolyMesh, Vec<f64>)> {
    positive(&[width])?;
    segments(steps, 1)?;
    editable(m)?;
    let adj = m.adjacency()?;
    if !(0.0..=1.).contains(&profile)
        || selected.is_empty()
        || selected.iter().any(|e| !adj.incidence.contains_key(e))
    {
        return Err(Invalid("invalid bevel selection or profile"));
    }
    if let Some(b) = breakup
        && (!b.scale.is_finite()
            || b.scale <= 0.
            || !(0.0..width * 0.5).contains(&b.amplitude)
            || steps == 1)
    {
        return Err(Invalid("invalid bevel breakup"));
    }
    budget(selected.len(), steps * 2)?;
    let normals = m
        .faces
        .iter()
        .map(|f| normal(&m.vertices, &f.vertices))
        .collect::<Result<Vec<_>>>()?;
    let mut out = PolyMesh {
        anchors: m.anchors.clone(),
        ..Default::default()
    };
    let hs = &adj.half_edges;
    let offsets = corner_offsets(m, hs, &normals, selected)?;
    let (widths, applied) = chain_widths(m, hs, selected, &offsets, width, clamp_overlap);
    let mut corners = vec![0; hs.len()];
    let mut local = vec![Vec::<u32>::new(); m.vertices.len()];
    for (i, h) in hs.iter().enumerate() {
        let b = h.vertex;
        let q = m.vertices[b as usize] + offsets[i] * widths[b as usize];
        let bucket = &mut local[b as usize];
        corners[i] = if let Some(&j) = bucket
            .iter()
            .find(|&&j| out.vertices[j as usize].distance(q) < 1e-9)
        {
            j
        } else {
            let id = out.vertices.len() as u32;
            out.vertices.push(q);
            bucket.push(id);
            id
        };
    }
    // Trim the two sides of an unselected edge to the same interval.
    let mut ends = vec![[0; 2]; hs.len()];
    for (i, h) in hs.iter().enumerate() {
        let twin = h.twin.unwrap();
        let a = h.vertex;
        let b = hs[h.next].vertex;
        let edge = edge_key(a, b);
        let d = m.vertices[b as usize] - m.vertices[a as usize];
        let (mut x, mut y) = (corners[i], corners[h.next]);
        if !selected.contains(&edge) {
            let other = corners[hs[twin].next];
            if (out.vertices[other as usize] - out.vertices[x as usize]).dot(d) > 0. {
                x = other;
            }
            let other = corners[twin];
            if (out.vertices[other as usize] - out.vertices[y as usize]).dot(d) < 0. {
                y = other;
            }
        }
        if (out.vertices[y as usize] - out.vertices[x as usize]).dot(d) <= 1e-5 * d.length() {
            return Err(width_error());
        }
        ends[i] = [x, y];
        let key = edge_key(x, y);
        if m.uv_seams.contains(&edge) {
            out.uv_seams.insert(key);
        }
        if m.hard_edges.contains(&edge) {
            out.hard_edges.insert(key);
        }
        if let Some(&s) = m.edge_creases.get(&edge) {
            out.edge_creases.insert(key, s);
        }
    }
    let mut offset = 0;
    for f in &m.faces {
        let n = f.vertices.len();
        let mut g = PolyFace {
            vertices: vec![],
            corners: vec![],
            ..f.clone()
        };
        for i in 0..n {
            let a = ends[offset + (i + n - 1) % n][1];
            let b = ends[offset + i][0];
            let mut attr = f.corners.get(i).cloned().unwrap_or_default();
            attr.normal = None;
            if a != b {
                g.vertices.push(a);
                g.corners.push(attr.clone());
            }
            g.vertices.push(b);
            g.corners.push(attr);
        }
        out.faces.push(g);
        offset += n;
    }
    // Adjacent strips can have exactly the same end section (e.g. a
    // cylinder's rim). Index each sample from the lower endpoint so both
    // orientations share the same rail, including the interior of the arc.
    let mut rails = BTreeMap::new();
    for &key in selected {
        let i = adj.incidence[&key][0];
        let h = &hs[i];
        let j = h.twin.unwrap();
        let (n0, n1) = (normals[h.face], normals[hs[j].face]);
        let edge = m.vertices[hs[h.next].vertex as usize] - m.vertices[h.vertex as usize];
        let turn = n0.cross(n1).dot(edge.normalize());
        if turn.abs() <= 1e-10 {
            return Err(Invalid("bevel requires a non-flat dihedral"));
        }
        let theta = n0.angle_between(n1);
        let actual = widths[key.0 as usize];
        let radius = turn.signum() * actual / (theta * 0.5).tan();
        let start = ends[i];
        let finish = [ends[j][1], ends[j][0]];
        let mut prev = start;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            let mut next = finish;
            if step != steps {
                let n = (n0 * ((1. - t) * theta).sin() + n1 * (t * theta).sin()) / theta.sin();
                for k in 0..2 {
                    let a = out.vertices[start[k] as usize];
                    let b = out.vertices[finish[k] as usize];
                    let mut p = a.lerp(b, t) + profile * radius * (n - n0.lerp(n1, t));
                    if let Some(noise) = breakup {
                        let seed = noise.seed ^ ((key.0 as u64) << 32) ^ key.1 as u64;
                        let x = DVec3::new(k as f64 * edge.length(), radius * t * theta, 0.)
                            / noise.scale;
                        p += n
                            * (noise.amplitude * actual / width)
                            * crate::smooth_edit::value_noise(x, seed);
                    }
                    let sample = if start[k] < finish[k] {
                        step
                    } else {
                        steps - step
                    };
                    let key = (edge_key(start[k], finish[k]), sample);
                    if let Some(&id) = rails.get(&key) {
                        let q = &mut out.vertices[id as usize];
                        *q = (*q + p) * 0.5;
                        next[k] = id;
                    } else {
                        next[k] = out.vertices.len() as u32;
                        rails.insert(key, next[k]);
                        out.vertices.push(p);
                    }
                }
            }
            let f = &m.faces[h.face];
            let mut g = subset(
                f,
                &[hs[h.next].corner, h.corner, h.corner, hs[h.next].corner],
            );
            g.vertices = vec![prev[1], prev[0], next[0], next[1]];
            for c in &mut g.corners {
                c.normal = None;
            }
            g.face_group = Some(FaceGroupId::new("bevel.strip")?);
            out.faces.push(g);
            prev = next;
        }
    }
    // At the end of an open chain splice a coplanar rail into the end face.
    // A separate patch between collinear samples would have zero area.
    if steps > 1 {
        for (fi, f) in out.faces[..m.faces.len()].iter_mut().enumerate() {
            let count = f.vertices.len();
            for j in (0..count).rev() {
                let next = (j + 1) % count;
                let (a, b) = (f.vertices[j], f.vertices[next]);
                let key = edge_key(a, b);
                if !rails.contains_key(&(key, 1)) {
                    continue;
                }
                let ids: Vec<_> = (1..steps)
                    .map(|s| rails[&(key, if a < b { s } else { steps - s })])
                    .collect();
                if ids.iter().any(|&i| {
                    (out.vertices[i as usize] - out.vertices[a as usize])
                        .dot(normals[fi])
                        .abs()
                        > 1e-8
                }) {
                    continue;
                }
                let attrs: Vec<_> = (1..steps)
                    .map(|s| {
                        crate::subdivision::mix(
                            &f.corners[j],
                            &f.corners[next],
                            s as f64 / steps as f64,
                        )
                    })
                    .collect();
                f.vertices.splice(j + 1..j + 1, ids);
                f.corners.splice(j + 1..j + 1, attrs);
            }
        }
    }
    let strips = out.faces.split_off(m.faces.len());
    for f in strips {
        if warped(&out.vertices, &f) {
            out.faces
                .extend([subset(&f, &[0, 1, 2]), subset(&f, &[0, 2, 3])]);
        } else {
            out.faces.push(f);
        }
    }
    close_joins(&mut out)?;
    let mut used = vec![false; out.vertices.len()];
    for &i in out.faces.iter().flat_map(|f| &f.vertices) {
        used[i as usize] = true;
    }
    if used.contains(&false) {
        let mut remap = vec![0; used.len()];
        let mut pts = vec![];
        for (i, &v) in out.vertices.iter().enumerate() {
            if used[i] {
                remap[i] = pts.len() as u32;
                pts.push(v);
            }
        }
        out.vertices = pts;
        for f in &mut out.faces {
            for i in &mut f.vertices {
                *i = remap[*i as usize];
            }
        }
        let key = |(a, b): Edge| edge_key(remap[a as usize], remap[b as usize]);
        out.uv_seams = out.uv_seams.into_iter().map(key).collect();
        out.hard_edges = out.hard_edges.into_iter().map(key).collect();
        out.edge_creases = out
            .edge_creases
            .into_iter()
            .map(|(e, s)| (key(e), s))
            .collect();
    }
    // The bevel can replace one source corner by several vertices. A wire
    // attached to a replaced corner has no unique successor.
    if !m.loose_edges.is_empty() {
        let mut remap = BTreeMap::new();
        for &(a, b) in &m.loose_edges {
            for v in [a, b] {
                if !local[v as usize].is_empty() {
                    return Err(Invalid("detach wires from the surface before bevel"));
                }
                remap.entry(v).or_insert_with(|| {
                    let next = out.vertices.len() as u32;
                    out.vertices.push(m.vertices[v as usize]);
                    next
                });
            }
            let key = edge_key(remap[&a], remap[&b]);
            out.loose_edges.insert(key);
            if m.hard_edges.contains(&(a, b)) {
                out.hard_edges.insert(key);
            }
            if m.uv_seams.contains(&(a, b)) {
                out.uv_seams.insert(key);
            }
            if let Some(&weight) = m.edge_creases.get(&(a, b)) {
                out.edge_creases.insert(key, weight);
            }
        }
    }
    if !out
        .to_trimesh()?
        .check_manifold_stats()?
        .is_closed_manifold()
    {
        return Err(error(Code::NonManifold, "bevel join failed"));
    }
    Ok((out, applied))
}

fn close_joins(m: &mut PolyMesh) -> Result<()> {
    let adj = m.adjacency()?;
    let mut links = BTreeMap::new();
    for hs in adj.incidence.values() {
        if let [h] = hs[..] {
            let e = &adj.half_edges[h];
            let b = adj.half_edges[e.next].vertex;
            if links.insert(b, (e.vertex, e.face)).is_some() {
                return Err(Invalid("branched bevel join"));
            }
        }
    }
    while let Some((&start, &(_, fi))) = links.first_key_value() {
        let mut path = vec![];
        let mut i = start;
        loop {
            path.push(i);
            i = links.remove(&i).ok_or(Invalid("broken bevel join"))?.0;
            if i == start {
                break;
            }
        }
        if path.len() < 3 {
            return Err(Invalid("collapsed bevel join"));
        }
        let mut g = m.faces[fi].clone();
        let attr = g.corners.first().cloned().unwrap_or_default();
        g.face_group = Some(FaceGroupId::new("bevel.join")?);
        g.corners = vec![attr; 3];
        if path.len() == 3 {
            g.vertices = path;
            m.faces.push(g);
            continue;
        }
        let center =
            path.iter().map(|&i| m.vertices[i as usize]).sum::<DVec3>() / path.len() as f64;
        let id = m.vertices.len() as u32;
        m.vertices.push(center);
        for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
            g.vertices = vec![a, b, id];
            m.faces.push(g.clone());
        }
    }
    Ok(())
}
