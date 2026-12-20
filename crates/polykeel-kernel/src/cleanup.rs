//! Conservative polygon cleanup. No proximity snapping or hole filling.
use crate::*;
use polykeel_mesh::{Edge, HalfEdge, edge_key};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct CleanupOptions {
    pub repair: bool,
    pub weld: bool,
    pub dissolve: bool,
    /// Keep automatically numbered poly_build groups distinct if a later
    /// material selector can still address them.
    pub preserve_face_ids: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct CleanupStats {
    pub welded_vertices: usize,
    pub dissolved_edges: usize,
    pub removed_faces: usize,
    pub removed_unused: usize,
}

fn merge_pair(m: &PolyMesh, a: &HalfEdge, b: &HalfEdge) -> PolyFace {
    merge_corners((&m.faces[a.face], a.corner), (&m.faces[b.face], b.corner))
}

/// Both direct dissolves and automatic cleanup splice the same oriented rings.
/// The caller decides whether the boundary is eligible for removal.
pub(crate) fn merge_corners(a: (&PolyFace, usize), b: (&PolyFace, usize)) -> PolyFace {
    let mut merged = a.0.clone();
    merged.vertices.clear();
    merged.corners.clear();
    for (f, corner) in [a, b] {
        for j in 1..f.vertices.len() {
            let i = (corner + j) % f.vertices.len();
            merged.vertices.push(f.vertices[i]);
            merged.corners.push(
                f.corners
                    .get(i)
                    .cloned()
                    .unwrap_or_else(CornerAttr::default),
            );
        }
    }
    merged
}

pub fn dissolve_edge(m: &mut PolyMesh, e: Edge) -> Result<()> {
    let adj = m.adjacency()?;
    let [a, b] = adj.incidence.get(&e).map(Vec::as_slice).unwrap_or_default() else {
        return Err(Invalid("dissolve requires two faces"));
    };
    let (a, b) = (&adj.half_edges[*a], &adj.half_edges[*b]);
    let merged = merge_pair(m, a, b);
    m.faces[a.face] = merged;
    m.faces.remove(b.face);
    m.hard_edges.remove(&e);
    m.edge_creases.remove(&e);
    m.uv_seams.remove(&e);
    Ok(())
}

fn marked(m: &PolyMesh, edge: Edge) -> bool {
    m.uv_seams.contains(&edge) || m.hard_edges.contains(&edge) || m.edge_creases.contains_key(&edge)
}

fn remap_origins(g: &mut Generated, ids: &[u32]) {
    g.vertex_provenance = std::mem::take(&mut g.vertex_provenance)
        .into_iter()
        .filter_map(|(i, v)| {
            ids.get(i as usize)
                .filter(|&&n| n != u32::MAX)
                .map(|&n| (n, v))
        })
        .collect();
}

fn repair(g: &mut Generated, stats: &mut CleanupStats) -> Result<()> {
    let m = &mut g.mesh;
    let adj = m.adjacency()?;
    let tol = polykeel_core::Tolerance::default()
        .at(polykeel_core::Aabb3::from_points(&m.vertices).map_or(0., |a| a.diagonal()));
    // Drop isolated zero-area triangles only. Import repair handles raw files
    // before polygon construction. Never remove a neighbor of a protected edge.
    m.faces.retain(|f| {
        let [a, b, c] = f.vertices[..] else {
            return true;
        };
        let remove =
            crate::modifiers_hard::degenerate([a, b, c].map(|i| m.vertices[i as usize]), tol)
                && [edge_key(a, b), edge_key(b, c), edge_key(c, a)]
                    .iter()
                    .all(|e| {
                        adj.incidence[e].len() == 1
                            && !m.hard_edges.contains(e)
                            && !m.uv_seams.contains(e)
                            && !m.edge_creases.contains_key(e)
                    });
        if remove {
            stats.removed_faces += 1;
        }
        !remove
    });
    if m.faces.is_empty() {
        return Err(Invalid("repair would remove every face"));
    }
    let (points, ids) = crate::modifiers_hard::compact_positions(
        &m.vertices,
        m.faces
            .iter()
            .flat_map(|f| f.vertices.iter().copied())
            .chain(m.loose_edges.iter().flat_map(|&(a, b)| [a, b])),
    );
    stats.removed_unused = m.vertices.len() - points.len();
    if stats.removed_unused == 0 {
        return Ok(());
    }
    m.vertices = points;
    for v in m.faces.iter_mut().flat_map(|f| &mut f.vertices) {
        *v = ids[*v as usize];
    }
    let map = |&(a, b): &Edge| edge_key(ids[a as usize], ids[b as usize]);
    m.loose_edges = m.loose_edges.iter().map(map).collect();
    m.hard_edges = m.hard_edges.iter().map(map).collect();
    m.uv_seams = m.uv_seams.iter().map(map).collect();
    m.edge_creases = m.edge_creases.iter().map(|(e, v)| (map(e), *v)).collect();
    remap_origins(g, &ids);
    Ok(())
}

/// Only stitch matching, oppositely directed boundary edges. Coincident
/// isolated points, split normals and ambiguous stacks stay separate.
fn weld_pairs(g: &Generated) -> Result<BTreeSet<Edge>> {
    let m = &g.mesh;
    let adj = m.adjacency()?;
    let mut locked = BTreeSet::new();
    let mut attrs = vec![None; m.vertices.len()];
    for &(a, b) in m
        .uv_seams
        .iter()
        .chain(&m.hard_edges)
        .chain(m.edge_creases.keys())
    {
        locked.extend([a, b]);
    }
    for f in &m.faces {
        let n = normal(&m.vertices, &f.vertices)?;
        for (i, &id) in f.vertices.iter().enumerate() {
            let c = f.corners.get(i);
            let attr = (&f.material_slot, c, c.and_then(|v| v.normal).unwrap_or(n));
            if attrs[id as usize]
                .replace(attr)
                .is_some_and(|old| old != attr)
            {
                locked.insert(id);
            }
        }
    }
    let mut coincident = BTreeMap::<_, Vec<u32>>::new();
    for id in adj
        .incidence
        .iter()
        .filter(|(_, h)| h.len() == 1)
        .flat_map(|(&(a, b), _)| [a, b])
        .collect::<BTreeSet<_>>()
    {
        let p = m.vertices[id as usize];
        coincident
            .entry(p.to_array().map(|v| if v == 0. { 0 } else { v.to_bits() }))
            .or_default()
            .push(id);
    }
    let mut partner = BTreeMap::new();
    for group in coincident.values() {
        if let &[a, b] = group.as_slice()
            && !locked.contains(&a)
            && !locked.contains(&b)
            && attrs[a as usize] == attrs[b as usize]
            && g.vertex_provenance.get(&a) == g.vertex_provenance.get(&b)
        {
            partner.insert(a, b);
            partner.insert(b, a);
        }
    }
    let mut pairs = BTreeSet::new();
    for incident in adj.incidence.values() {
        let &[i] = incident.as_slice() else { continue };
        let h = &adj.half_edges[i];
        let (a, b) = (h.vertex, adj.half_edges[h.next].vertex);
        if let (Some(&u), Some(&v)) = (partner.get(&a), partner.get(&b))
            && let Some(&[other]) = adj.incidence.get(&edge_key(u, v)).map(Vec::as_slice)
            && adj.half_edges[other].vertex == v
            && adj.half_edges[other].face != h.face
        {
            pairs.extend([edge_key(a, u), edge_key(b, v)]);
        }
    }
    Ok(pairs)
}

fn same_region(g: &Generated, a: &PolyFace, b: &PolyFace, strict: bool) -> bool {
    if a.material_slot != b.material_slot {
        return false;
    }
    if a.provenance == b.provenance && a.face_group == b.face_group {
        return true;
    }
    let (Some(p), Some(q)) = (
        g.provenance.get(a.provenance),
        g.provenance.get(b.provenance),
    ) else {
        return false;
    };
    !strict
        && p.operation == "poly_build"
        && q.operation == "poly_build"
        && p.tags == q.tags
        && p.owner == q.owner
        && a.face_group.as_ref().is_some_and(|v| v.as_str() == p.role)
        && b.face_group.as_ref().is_some_and(|v| v.as_str() == q.role)
}

/// Dissolve only two coplanar triangles forming a convex quad. A new diagonal
/// must reproduce the same affine UV map and constant color/normal.
fn safe_quad(mesh: &PolyMesh, f: &PolyFace) -> bool {
    let p: Vec<_> = f
        .vertices
        .iter()
        .map(|&i| mesh.vertices[i as usize])
        .collect();
    let e = p[1] - p[0];
    let h = p[2] - p[0];
    let d = p[3] - p[0];
    let cross = e.cross(h);
    let Some(n) = cross.try_normalize() else {
        return false;
    };
    if d.dot(n).abs() > 1e-10
        || (0..4).any(|i| {
            let (a, b, c) = (p[i], p[(i + 1) % 4], p[(i + 2) % 4]);
            (b - a).cross(c - b).dot(n) <= 0.
        })
    {
        return false;
    }
    let first = &f.corners[0];
    if f.corners.iter().any(|c| {
        c.normal != first.normal || c.color != first.color || !c.uvs.keys().eq(first.uvs.keys())
    }) {
        return false;
    }
    let x = d.cross(h).dot(n) / cross.length();
    let y = e.cross(d).dot(n) / cross.length();
    first.uvs.iter().all(|(key, &uv)| {
        let expected = uv + (f.corners[1].uvs[key] - uv) * x + (f.corners[2].uvs[key] - uv) * y;
        expected.abs_diff_eq(f.corners[3].uvs[key], 1e-9)
    })
}

fn dissolve_flat(g: &mut Generated, strict: bool) -> Result<usize> {
    let adj = g.adjacency()?;
    let mut used = vec![false; g.faces.len()];
    let mut remove = vec![false; g.faces.len()];
    let mut count = 0;
    for (&edge, incident) in &adj.incidence {
        let &[i, j] = incident.as_slice() else {
            continue;
        };
        let (a, b) = (&adj.half_edges[i], &adj.half_edges[j]);
        if a.twin != Some(j) || used[a.face] || used[b.face] || marked(g, edge) {
            continue;
        }
        let (fa, fb) = (&g.faces[a.face], &g.faces[b.face]);
        if fa.vertices.len() != 3
            || fb.vertices.len() != 3
            || !same_region(g, fa, fb, strict)
            || fa.corners.get(a.corner) != fb.corners.get((b.corner + 1) % 3)
            || fa.corners.get((a.corner + 1) % 3) != fb.corners.get(b.corner)
        {
            continue;
        }
        let merged = merge_pair(g, a, b);
        if !safe_quad(g, &merged) {
            continue;
        }
        g.mesh.faces[a.face] = merged;
        used[a.face] = true;
        used[b.face] = true;
        remove[b.face] = true;
        count += 1;
    }
    let mut keep = remove.into_iter();
    g.mesh.faces.retain(|_| !keep.next().unwrap());
    Ok(count)
}

pub fn cleanup(input: &Generated, options: CleanupOptions) -> Result<(Generated, CleanupStats)> {
    if !options.weld && !options.dissolve && !options.repair {
        return Err(Invalid("enable at least one cleanup step"));
    }
    editable(input)?;
    let mut out = input.clone();
    let mut stats = CleanupStats::default();
    if options.repair {
        repair(&mut out, &mut stats)?;
    }
    if options.weld {
        let pairs = weld_pairs(&out)?;
        if !pairs.is_empty() {
            let (m, welded, ids) =
                crate::smooth_edit::weld_compatible(&out, 0., true, true, |a, b| {
                    pairs.contains(&edge_key(a, b))
                })?;
            if welded.removed_faces != 0 {
                return Err(Invalid("cleanup would collapse a face"));
            }
            stats.welded_vertices = welded.merged_vertices;
            out.mesh = m;
            remap_origins(&mut out, &ids);
        }
    }
    if options.dissolve {
        stats.dissolved_edges = dissolve_flat(&mut out, options.preserve_face_ids)?;
    }
    let check = surface_trimesh(&out)?.check_manifold_stats()?;
    if check.non_manifold_edges
        + check.non_manifold_vertices
        + check.inconsistent_winding
        + check.degenerate_faces
        != 0
    {
        return Err(error(
            Code::NonManifold,
            "cleanup cannot resolve ambiguous topology",
        ));
    }
    Ok((out, stats))
}
