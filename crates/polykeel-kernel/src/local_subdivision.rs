//! Linear patch subdivision. A boundary split is shared by both incident
//! loops. Only selected faces acquire interior edges or recurse at level > 1.
use crate::subdivision::{center_corner, mix};
use crate::*;
use polykeel_mesh::{Edge, EditableMesh, edge_key, loop_edges};
use std::collections::BTreeSet;

mod cut;
pub(super) use cut::Cut;

type Surface<'a> = EditableMesh<'a>;

fn unsupported(reason: &'static str) -> PolykeelError {
    error(Code::SubdivTransitionUnsupported, reason)
}

pub(crate) fn split(m: &mut Surface<'_>, (a, b): Edge, t: f64) -> Result<u32> {
    if !(0. < t && t < 1.) {
        return Err(Invalid("invalid split fraction"));
    }
    let key = edge_key(a, b);
    let faces = m.edge_faces(key);
    if faces.len() > 2 {
        return Err(unsupported("non-manifold split edge"));
    }
    let flags = m.flags(key);
    let wire = faces.is_empty();
    if wire {
        m.delete_edge(key, false)?;
    } else if let [s, t] = faces[..] {
        let forward = |i| {
            let vs = m.face_vertices(i).unwrap();
            let j = vs.iter().position(|v| *v == a).unwrap();
            vs[(j + 1) % vs.len()] == b
        };
        if forward(s) == forward(t) {
            return Err(unsupported("inconsistent split winding"));
        }
    }
    let p = m.point(a).ok_or(Invalid("unknown edge"))?;
    let q = m.point(b).ok_or(Invalid("unknown edge"))?;
    let v = m.add_vertex(p.lerp(q, t))?;
    for fi in faces {
        let mut f = m.face(fi)?;
        let i = loop_edges(&f.vertices).position(|e| e == key).unwrap();
        if !f.corners.is_empty() {
            let j = (i + 1) % f.corners.len();
            let factor = if f.vertices[i] == a { t } else { 1. - t };
            let (left, right) = (&f.corners[i], &f.corners[j]);
            if !left.uvs.keys().eq(right.uvs.keys()) {
                return Err(error(
                    Code::UvRebindRequired,
                    "incomplete UVs across split edge",
                ));
            }
            let mut c = mix(left, right, factor);
            if let (Some(x), Some(y)) = (left.normal, right.normal) {
                c.normal = Some(unit(x.lerp(y, factor))?);
            }
            f.corners.insert(i + 1, c);
        }
        f.vertices.insert(i + 1, v);
        m.replace_face(fi, f)?;
    }
    for child in [edge_key(a, v), edge_key(b, v)] {
        if wire {
            m.add_edge(child)?;
        }
        m.set_flags(child, flags);
    }
    Ok(v)
}

fn check(levels: usize, count: usize, factor: usize) -> Result<()> {
    if count == 0 || levels == 0 {
        return Err(Invalid("empty or zero-level subdivision"));
    }
    if levels > 10 {
        return Err(error(
            Code::ResourceBudgetExceeded,
            "too many subdivision levels",
        ));
    }
    // The budget is charged to the edit, independent of the size of the base.
    budget(count, factor.pow(levels as u32))
}

pub(crate) fn subdivide_edges(m: &mut Surface<'_>, edges: &[Edge], levels: usize) -> Result<()> {
    let mut current = edges
        .iter()
        .map(|&(a, b)| edge_key(a, b))
        .collect::<BTreeSet<_>>();
    check(levels, current.len(), 2)?;
    for _ in 0..levels {
        let mut next = BTreeSet::new();
        for (a, b) in current {
            let mid = split(m, (a, b), 0.5)?;
            next.extend([edge_key(a, mid), edge_key(b, mid)]);
        }
        current = next;
    }
    Ok(())
}

fn children(f: &PolyFace, mut ring: PolyFace, center: Option<u32>) -> Vec<PolyFace> {
    let n = f.vertices.len();
    // All boundary points and interpolated corners are already in this ring.
    debug_assert_eq!(ring.vertices.len(), 2 * n);
    if let Some(id) = center {
        ring.vertices.push(id);
        if !f.corners.is_empty() {
            let mut corner = center_corner(&f.corners);
            if f.corners.iter().all(|c| c.normal.is_some()) {
                corner.normal = f
                    .corners
                    .iter()
                    .filter_map(|c| c.normal)
                    .sum::<DVec3>()
                    .try_normalize();
            }
            ring.corners.push(corner);
        }
        (0..n)
            .map(|i| {
                let j = 2 * i;
                subset(&ring, &[j, j + 1, 2 * n, (j + 2 * n - 1) % (2 * n)])
            })
            .collect()
    } else {
        [[0, 1, 5], [2, 3, 1], [4, 5, 3], [1, 3, 5]]
            .map(|ids| subset(&ring, &ids))
            .into()
    }
}

pub(crate) fn subdivide_faces(m: &mut Surface<'_>, faces: &[u32], levels: usize) -> Result<()> {
    let mut current: BTreeSet<_> = faces.iter().copied().collect();
    check(levels, current.len(), 4)?;
    for level in 0..levels {
        let mut originals = Vec::with_capacity(current.len());
        let mut edges = BTreeSet::new();
        let mut count = 0;
        for fi in current {
            let f = m.face(fi)?;
            count += f.vertices.len().max(4);
            budget(count, 4usize.pow((levels - level - 1) as u32))?;
            edges.extend(loop_edges(&f.vertices));
            originals.push((fi, f));
        }
        for edge in edges {
            split(m, edge, 0.5)?;
        }
        current = BTreeSet::new();
        for (fi, parent) in originals {
            let positions: Vec<_> = parent
                .vertices
                .iter()
                .map(|&i| m.point(i).unwrap())
                .collect();
            let center = if positions.len() == 3 {
                None
            } else {
                let p = positions.iter().copied().sum::<DVec3>() / positions.len() as f64;
                // A fan leaving a concave polygon would silently invert part of
                // the patch. Reject unsupported transitions before publication.
                let n = positions
                    .iter()
                    .zip(positions.iter().cycle().skip(1))
                    .map(|(&a, &b)| (a - p).cross(b - p))
                    .sum::<DVec3>();
                if positions
                    .iter()
                    .zip(positions.iter().cycle().skip(1))
                    .any(|(&a, &b)| n.dot((a - p).cross(b - p)) <= 0.)
                {
                    return Err(unsupported("face center outside the visible kernel"));
                }
                Some(m.add_vertex(p)?)
            };
            let mut parts = children(&parent, m.face(fi)?, center).into_iter();
            let first = parts.next().unwrap();
            // Attach every child before releasing the parent so a boundary
            // never loses its last user and therefore its hard/seam flags.
            for child in parts {
                current.insert(m.add_face(child)?);
            }
            m.replace_face(fi, first)?;
            current.insert(fi);
        }
    }
    Ok(())
}
