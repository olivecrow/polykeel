use crate::local_subdivision;
use crate::profile_ops::inset_loop;
use crate::*;
use polykeel_mesh::{Edge, EdgeFlags, EditableMesh, edge_key, loop_edges};
use std::collections::BTreeSet;

pub fn poly_build(
    vertices: &[DVec3],
    faces: &[Vec<u32>],
    face_tags: &[Vec<String>],
) -> Result<Generated> {
    if !face_tags.is_empty() && face_tags.len() != faces.len() {
        return Err(Invalid("face tag count"));
    }
    let mut out = Generated::default();
    out.mesh.vertices = vertices.to_vec();
    for (i, v) in faces.iter().enumerate() {
        let role = format!("face.{i}");
        let tags = face_tags.get(i).cloned().unwrap_or_default();
        let t = out.template("poly_build", &role, &RoleTags::from([(role.clone(), tags)]))?;
        out.face(&t, v.clone());
    }
    out.to_trimesh()?;
    Ok(out)
}

/// Geometry-only publication of an indexed net. Stream triangles straight
/// through. Only the modified n-gons need corner records and tessellation.
pub fn indexed_geometry(m: &EditableMesh<'_>) -> Result<(TriMesh, Vec<Edge>)> {
    let map = m.vertex_remap();
    let compact = |v: u32| map.as_ref().map_or(v, |r| r[v as usize]);
    let mut out = TriMesh {
        positions: Vec::with_capacity(m.vertex_count()),
        indices: Vec::with_capacity(m.triangle_count()),
        ..Default::default()
    };
    out.positions
        .extend(m.vertex_ids().map(|i| m.point(i).unwrap()));
    triangulate_faces(m, m.face_ids(), compact, &mut out)?;
    let edges = m
        .loose_edges()
        .iter()
        .map(|(a, b)| (compact(a), compact(b)))
        .collect();
    Ok((out, edges))
}

#[derive(Clone, Debug)]
pub enum MeshEdit {
    AddVertex(DVec3),
    MoveVertex { vertex: u32, position: DVec3 },
    DeleteVertex(u32),
    DeleteVertexCascade(u32),
    AddEdge(Edge),
    DeleteEdge { edge: Edge, cascade: bool },
    DeleteEdges { edges: Vec<Edge>, cascade: bool },
    SplitEdge { edge: Edge, t: f64 },
    ConnectEdge(Edge),
    DissolveEdge(Edge),
    CreateFace(PolyFace),
    ExtrudeFace { face: usize, distance: f64 },
    InsetFace { face: usize, width: f64 },
    DeleteFace(usize),
    SubdivideEdges { edges: Vec<Edge>, levels: usize },
    SubdivideFaces { faces: Vec<u32>, levels: usize },
    SmoothFaces { faces: Vec<u32>, levels: usize },
}

fn polygon_points(m: &EditableMesh<'_>, f: &PolyFace) -> Result<Vec<DVec3>> {
    f.vertices
        .iter()
        .map(|&v| m.point(v).ok_or(Invalid("missing vertex")))
        .collect()
}
fn direction(m: &EditableMesh<'_>, f: &PolyFace) -> Result<DVec3> {
    let points = polygon_points(m, f)?;
    normal(&points, &(0..points.len() as u32).collect::<Vec<_>>())
}

fn connect(m: &mut EditableMesh<'_>, a: u32, b: u32) -> Result<()> {
    let mut candidate = None;
    if a == b || m.has_edge((a, b)) {
        return Err(Invalid("invalid or duplicate diagonal"));
    }
    for &fi in m.incident_faces(a) {
        let fv = m.face_vertices(fi).unwrap();
        let find = |id| fv.iter().position(|&v| v == id);
        if let (Some(i), Some(j)) = (find(a), find(b)) {
            if candidate.is_some() {
                return Err(Invalid("ambiguous diagonal"));
            }
            candidate = Some((fi, i.min(j), i.max(j)));
        }
    }
    let (fi, i, j) = candidate.ok_or(Invalid("no shared face"))?;
    let f = m.face(fi)?;
    let left = subset(&f, &(i..=j).collect::<Vec<_>>());
    let right = subset(&f, &(j..f.vertices.len()).chain(0..=i).collect::<Vec<_>>());
    let n = direction(m, &f)?;
    for g in [&left, &right] {
        if n.dot(direction(m, g)?) <= 0. {
            return Err(Invalid("exterior diagonal"));
        }
    }
    m.add_face(right)?;
    m.replace_face(fi, left)
}

fn dissolve(m: &mut EditableMesh<'_>, edge: Edge) -> Result<()> {
    let e = edge_key(edge.0, edge.1);
    let faces = m.edge_faces(e);
    let [a, b] = faces[..] else {
        return Err(Invalid("dissolve requires two faces"));
    };
    let first = m.face(a)?;
    let other = m.face(b)?;
    if m.flags(e) != EdgeFlags::default()
        || first.material_slot != other.material_slot
        || first.face_group != other.face_group
        || first.provenance != other.provenance
    {
        return Err(Invalid("cannot dissolve protected or semantic boundary"));
    }
    let corner = |f: &PolyFace| loop_edges(&f.vertices).position(|k| k == e).unwrap();
    let (i, j) = (corner(&first), corner(&other));
    if first.vertices[i] == other.vertices[j] {
        return Err(Invalid("inconsistent dissolve winding"));
    }
    let merged = crate::cleanup::merge_corners((&first, i), (&other, j));
    m.replace_face(a, merged)?;
    m.delete_face(b)
}
fn expand(m: &mut EditableMesh<'_>, fi: u32, value: f64, inset: bool) -> Result<()> {
    let f = m.face(fi)?;
    let n = direction(m, &f)?;
    let path: Vec<_> = polygon_points(m, &f)?;
    let count = path.len();
    let first = m.next_vertex();
    if inset {
        positive(&[value])?;
        let u = unit(path[1] - path[0])?;
        let v = n.cross(u);
        let uv: Vec<_> = path
            .iter()
            .map(|&p| {
                let q = p - path[0];
                DVec2::new(u.dot(q), v.dot(q))
            })
            .collect();
        for p in inset_loop(&uv, value)? {
            m.add_vertex(path[0] + p.x * u + p.y * v)?;
        }
    } else {
        positive(&[value.abs()])?;
        for &p in &path {
            m.add_vertex(p + n * value)?;
        }
    }
    for i in 0..count {
        let j = (i + 1) % count;
        let mut side = subset(&f, &[i, j, j, i]);
        side.vertices[2] = first + j as u32;
        side.vertices[3] = first + i as u32;
        side.face_group = Some(FaceGroupId::new(if inset {
            "inset.rim"
        } else {
            "extrude.side"
        })?);
        for c in &mut side.corners {
            c.normal = None;
        }
        m.add_face(side)?;
    }
    let mut cap = f;
    cap.vertices = (first..first + count as u32).collect();
    m.replace_face(fi, cap)
}

impl Generated {
    /// Release the dense source once per modifier. Local operations keep raw
    /// handles, and vertex provenance follows the same final compaction.
    pub fn edit_control_net(
        &mut self,
        apply: impl FnOnce(&mut EditableMesh<'_>, &mut ProvenanceTable) -> Result<()>,
    ) -> Result<()> {
        let mut work = EditableMesh::from_polygons(&self.mesh)?;
        let mesh = self.provenance.transaction(|table| {
            apply(&mut work, table)?;
            work.to_polygons()
        })?;
        if let Some(ids) = work.vertex_remap() {
            self.vertex_provenance = self
                .vertex_provenance
                .iter()
                .filter_map(|(&i, &p)| {
                    ids.get(i as usize)
                        .copied()
                        .filter(|&v| v != u32::MAX)
                        .map(|v| (v, p))
                })
                .collect();
        }
        self.mesh = mesh;
        Ok(())
    }

    pub fn apply_edits(&mut self, edits: &[MeshEdit], cap_tag: Option<&str>) -> Result<()> {
        self.edit_control_net(|work, table| apply_tracked_edits(work, table, edits, cap_tag))
    }
}

pub(super) fn mark_split(r: &mut ProvenanceRecord) {
    r.mapping_shape = match r.mapping_shape {
        MappingShape::Merged | MappingShape::ManyToMany => MappingShape::ManyToMany,
        _ => MappingShape::Split,
    };
}

fn annotate(
    m: &mut EditableMesh<'_>,
    table: &mut ProvenanceTable,
    i: u32,
    tag: Option<(&str, bool)>,
    split: bool,
) -> Result<()> {
    let mut r = table
        .get(m.face_info(i).ok_or(Invalid("unknown face"))?.provenance)
        .cloned()
        .ok_or(Invalid("missing provenance"))?;
    if let Some((name, add)) = tag {
        r.tags.retain(|t| t != name);
        if add {
            r.tags.push(name.to_owned());
        }
    }
    if split {
        mark_split(&mut r);
    }
    let id = table.intern(r)?;
    m.set_provenance(i, id)
}

pub fn set_face_tag(
    m: &mut EditableMesh<'_>,
    table: &mut ProvenanceTable,
    i: u32,
    tag: &str,
    enabled: bool,
) -> Result<()> {
    annotate(m, table, i, Some((tag, enabled)), false)
}

/// Tag the cap only. Split children keep their semantic parent, so guards
/// can still distinguish the original face from a one-to-many mapping.
pub fn apply_tracked_edits(
    m: &mut EditableMesh<'_>,
    table: &mut ProvenanceTable,
    edits: &[MeshEdit],
    cap_tag: Option<&str>,
) -> Result<()> {
    if cap_tag.is_some()
        && edits
            .iter()
            .any(|e| !matches!(e, MeshEdit::InsetFace { .. } | MeshEdit::ExtrudeFace { .. }))
    {
        return Err(Invalid("cap tags require face expansion"));
    }
    table.transaction(|t| run_edits(m, edits, Some(t), cap_tag))
}

/// Local transaction over an indexed, possibly very large, control net. Only
/// dirty loops are triangulated for validation. Vertex and face IDs are stable.
pub fn apply_local_edits(m: &mut EditableMesh<'_>, edits: &[MeshEdit]) -> Result<()> {
    run_edits(m, edits, None, None)
}

fn run_edits(
    m: &mut EditableMesh<'_>,
    edits: &[MeshEdit],
    mut table: Option<&mut ProvenanceTable>,
    cap_tag: Option<&str>,
) -> Result<()> {
    let face_id = |fi: usize| u32::try_from(fi).map_err(|_| Invalid("face id overflow"));
    // These primitive writes already reject every failure before publishing.
    // Keep the full journal for compound batches, attributed polygons, edits
    // with post-validation, and any operation touching a cached edge order.
    if let [one] = edits {
        use MeshEdit::*;
        if let AddVertex(p) = *one {
            return m.add_vertex(p).map(drop);
        }
        if m.can_commit_directly() {
            match one {
                AddEdge(e) => return m.add_edge(*e),
                DeleteVertex(v) => return m.delete_vertex(*v, false),
                DeleteFace(f) => return m.delete_face(face_id(*f)?),
                DeleteVertexCascade(v) => return m.delete_vertex(*v, true),
                DeleteEdge { edge, cascade } => return m.delete_edge(*edge, *cascade),
                DeleteEdges { edges, cascade } if edges.len() == 1 => {
                    return m.delete_edge(edges[0], *cascade);
                }
                SubdivideEdges { edges, levels: 1 } if edges.len() == 1 => {
                    let e = edge_key(edges[0].0, edges[0].1);
                    if let Some(plan) = local_subdivision::Cut::edge(m, e, 0.5) {
                        return plan.publish(m, None);
                    }
                }
                SplitEdge { edge, t } => {
                    if let Some(plan) = local_subdivision::Cut::edge(m, *edge, *t) {
                        return plan.publish(m, None);
                    }
                }
                SubdivideFaces { faces, levels: 1 } if faces.len() == 1 => {
                    if let Some(plan) = local_subdivision::Cut::face(m, faces[0]) {
                        return plan.publish(m, table);
                    }
                }
                CreateFace(f) if f.vertices.len() == 3 && f.corners.is_empty() => {
                    let [a, b, c] = f.vertices[..] else {
                        unreachable!()
                    };
                    let points = [a, b, c].map(|v| m.point(v));
                    if let [Some(x), Some(y), Some(z)] = points
                        && a != b
                        && a != c
                        && b != c
                        && !m.has_authored_uvs()
                    {
                        validate_local_triangle([x, y, z], m.next_face())?;
                        return m.add_face(f.clone()).map(drop);
                    }
                }
                _ => {}
            }
        }
    }
    m.transaction(
        |work| {
            for edit in edits {
                use MeshEdit::*;
                let before = work.next_face();
                match *edit {
                    AddVertex(p) => {
                        work.add_vertex(p)?;
                    }
                    MoveVertex { vertex, position } => work.move_vertex(vertex, position)?,
                    DeleteVertex(v) => work.delete_vertex(v, false)?,
                    DeleteVertexCascade(v) => work.delete_vertex(v, true)?,
                    AddEdge(e) => work.add_edge(e)?,
                    DeleteEdge { edge, cascade } => work.delete_edge(edge, cascade)?,
                    DeleteEdges { ref edges, cascade } => work.delete_edges(edges, cascade)?,
                    DeleteFace(i) => work.delete_face(face_id(i)?)?,
                    CreateFace(ref f) => {
                        work.add_face(f.clone())?;
                    }
                    SplitEdge { edge, t } => {
                        local_subdivision::split(work, edge, t)?;
                    }
                    ConnectEdge((a, b)) => connect(work, a, b)?,
                    DissolveEdge(e) => dissolve(work, e)?,
                    ExtrudeFace { face, distance } => {
                        expand(work, face_id(face)?, distance, false)?
                    }
                    InsetFace { face, width } => expand(work, face_id(face)?, width, true)?,
                    SubdivideEdges { ref edges, levels } => {
                        local_subdivision::subdivide_edges(work, edges, levels)?
                    }
                    SubdivideFaces { ref faces, levels } => {
                        local_subdivision::subdivide_faces(work, faces, levels, false)?
                    }
                    SmoothFaces { ref faces, levels } => {
                        local_subdivision::subdivide_faces(work, faces, levels, true)?
                    }
                }
                if let Some(t) = table.as_deref_mut() {
                    match edit {
                        SubdivideFaces { faces, .. } | SmoothFaces { faces, .. } => {
                            for id in faces.iter().copied().chain(before..work.next_face()) {
                                annotate(work, t, id, None, true)?;
                            }
                        }
                        InsetFace { face, .. } | ExtrudeFace { face, .. } => {
                            if let Some(tag) = cap_tag {
                                set_face_tag(work, t, face_id(*face)?, tag, true)?;
                                for id in before..work.next_face() {
                                    set_face_tag(work, t, id, tag, false)?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(())
        },
        validate_changes,
    )
}

pub(super) fn validate_local_triangle(points: [DVec3; 3], id: u32) -> Result<()> {
    let extent = polykeel_core::Aabb3::from_points(&points)
        .unwrap()
        .diagonal();
    polykeel_mesh::validate_triangle(
        points,
        polykeel_core::Tolerance::default().at(extent),
        id as usize,
        0,
    )
}

fn validate_changes(work: &EditableMesh<'_>, dirty: &[u32]) -> Result<()> {
    let mut check = PolyMesh::default();
    for &i in dirty {
        if work.face_vertices(i).is_none() {
            continue;
        }
        let mut face = work.face(i)?;
        if let [a, b, c] = face.vertices[..]
            && face.corners.is_empty()
        {
            let points = [a, b, c].map(|v| work.point(v).unwrap());
            validate_local_triangle(points, i)?;
            continue;
        }
        let start = check.vertices.len() as u32;
        check.vertices.extend(polygon_points(work, &face)?);
        face.vertices = (start..check.vertices.len() as u32).collect();
        check.faces.push(face);
    }
    if !check.faces.is_empty() {
        surface_trimesh(&check)?;
    }
    Ok(())
}

/// Dense compatibility entry point. Compact and verify the result once, at
/// publication. Use apply_local_edits to keep the same index across requests.
pub fn mesh_edit(mesh: &PolyMesh, edits: &[MeshEdit]) -> Result<PolyMesh> {
    let mut work = EditableMesh::from_polygons(mesh)?;
    // The dense API historically used Vec::remove for faces, unlike the
    // stable handles in the resident API. Translate subsequent face ordinals
    // here, without moving any face during the transaction.
    let mut translated;
    let edits = if edits
        .iter()
        .rev()
        .skip(1)
        .any(|e| matches!(e, MeshEdit::DeleteFace(_)))
    {
        translated = edits.to_vec();
        let mut removed = BTreeSet::new();
        for op in &mut translated {
            let original = |mut id: usize| {
                for &v in &removed {
                    if v > id {
                        break;
                    }
                    id = id.saturating_add(1);
                }
                id
            };
            match op {
                MeshEdit::DeleteFace(f) => {
                    *f = original(*f);
                    removed.insert(*f);
                }
                MeshEdit::InsetFace { face, .. } | MeshEdit::ExtrudeFace { face, .. } => {
                    *face = original(*face)
                }
                MeshEdit::SubdivideFaces { faces, .. } | MeshEdit::SmoothFaces { faces, .. } => {
                    for f in faces {
                        *f = u32::try_from(original(*f as usize))
                            .map_err(|_| Invalid("face id overflow"))?;
                    }
                }
                _ => {}
            }
        }
        &translated
    } else {
        edits
    };
    apply_local_edits(&mut work, edits)?;
    let out = work.to_polygons()?;
    out.to_trimesh()?;
    Ok(out)
}

/// Compact just the selected polygon loops for isolated inspection.
pub fn indexed_faces(m: &EditableMesh<'_>, faces: &BTreeSet<u32>) -> Result<TriMesh> {
    let mut out = TriMesh::default();
    let mut map = std::collections::HashMap::new();
    for &f in faces {
        for &v in m.face_vertices(f).ok_or(Invalid("missing indexed face"))? {
            map.entry(v).or_insert_with(|| {
                out.positions.push(m.point(v).unwrap());
                out.positions.len() as u32 - 1
            });
        }
    }
    triangulate_faces(m, faces.iter().copied(), |v| map[&v], &mut out)?;
    Ok(out)
}

fn triangulate_faces(
    m: &EditableMesh<'_>,
    faces: impl Iterator<Item = u32>,
    compact: impl Fn(u32) -> u32 + Copy,
    out: &mut TriMesh,
) -> Result<()> {
    for f in faces {
        let ids = m.face_vertices(f).ok_or(Invalid("missing indexed face"))?;
        if let &[a, b, c] = ids {
            out.indices.push([a, b, c].map(compact));
        } else {
            let mut face = m.face(f)?;
            let positions = polygon_points(m, &face)?;
            face.vertices = (0..ids.len() as u32).collect();
            let local = PolyMesh {
                vertices: positions,
                faces: vec![face],
                ..Default::default()
            };
            let triangles = surface_trimesh(&local)?;
            out.indices.extend(
                triangles
                    .indices
                    .into_iter()
                    .map(|t| t.map(|i| compact(ids[i as usize]))),
            );
        }
    }
    out.validate()
}
