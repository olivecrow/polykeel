use crate::profile_ops::inset_loop;
use crate::subdivision::mix;
use crate::*;
use polykeel_mesh::{Edge, edge_key};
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

#[derive(Clone, Debug)]
pub enum MeshEdit {
    AddVertex(DVec3),
    MoveVertex { vertex: u32, position: DVec3 },
    DeleteVertex(u32),
    SplitEdge { edge: Edge, t: f64 },
    ConnectEdge(Edge),
    ExtrudeFace { face: usize, distance: f64 },
    InsetFace { face: usize, width: f64 },
    DeleteFace(usize),
}
fn split(m: &mut PolyMesh, edge: Edge, t: f64) -> Result<()> {
    let (a, b) = edge;
    let adj = m.adjacency()?;
    let hs = adj.incidence.get(&edge).ok_or(Invalid("unknown edge"))?;
    if !(0. < t && t < 1.) {
        return Err(Invalid("invalid split fraction"));
    }
    let new = m.vertices.len() as u32;
    m.vertices
        .push(m.vertices[a as usize].lerp(m.vertices[b as usize], t));
    for &h in hs {
        let e = &adj.half_edges[h];
        let f = &mut m.faces[e.face];
        let i = e.corner;
        if !f.corners.is_empty() {
            let c = mix(
                &f.corners[i],
                &f.corners[(i + 1) % f.corners.len()],
                if e.vertex == a { t } else { 1. - t },
            );
            f.corners.insert(i + 1, c);
        }
        f.vertices.insert(i + 1, new);
    }
    split_marks(m, edge, new);
    Ok(())
}

pub(crate) fn split_marks(m: &mut PolyMesh, edge: Edge, new: u32) {
    let (a, b) = edge;
    let children = [edge_key(a, new), edge_key(b, new)];
    if let Some(s) = m.edge_creases.remove(&edge) {
        m.edge_creases.extend(children.map(|e| (e, s)));
    }
    for set in [&mut m.hard_edges, &mut m.uv_seams] {
        if set.remove(&edge) {
            set.extend(children);
        }
    }
}
fn connect(m: &mut PolyMesh, a: u32, b: u32) -> Result<()> {
    let mut candidate = None;
    for (fi, f) in m.faces.iter().enumerate() {
        let find = |id| f.vertices.iter().position(|&v| v == id);
        if let (Some(i), Some(j)) = (find(a), find(b)) {
            let (i, j) = (i.min(j), i.max(j));
            if j - i <= 1 || j - i + 1 == f.vertices.len() || candidate.is_some() {
                return Err(Invalid("ambiguous diagonal"));
            }
            candidate = Some((fi, i, j));
        }
    }
    let (fi, i, j) = candidate.ok_or(Invalid("no shared face"))?;
    let f = &m.faces[fi];
    let left = subset(f, &(i..=j).collect::<Vec<_>>());
    let right = subset(f, &(j..f.vertices.len()).chain(0..=i).collect::<Vec<_>>());
    let n = normal(&m.vertices, &f.vertices)?;
    for g in [&left, &right] {
        if n.dot(normal(&m.vertices, &g.vertices)?) <= 0. {
            return Err(Invalid("exterior diagonal"));
        }
    }
    m.faces[fi] = left;
    m.faces.push(right);
    Ok(())
}
fn expand(m: &mut PolyMesh, fi: usize, value: f64, inset: bool) -> Result<()> {
    let f = m.faces.get(fi).ok_or(Invalid("unknown face"))?.clone();
    let n = normal(&m.vertices, &f.vertices)?;
    let path: Vec<_> = f.vertices.iter().map(|&i| m.vertices[i as usize]).collect();
    let count = path.len();
    let first = m.vertices.len() as u32;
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
        m.vertices.extend(
            inset_loop(&uv, value)?
                .iter()
                .map(|p| path[0] + p.x * u + p.y * v),
        );
    } else {
        positive(&[value.abs()])?;
        m.vertices.extend(path.iter().map(|&p| p + n * value));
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
        m.faces.push(side);
    }
    m.faces[fi].vertices = (first..first + count as u32).collect();
    Ok(())
}

impl Generated {
    /// Inset and extrude keep the cap index and append rims or side walls.
    /// A reused cap tag must not spread to those new faces.
    pub fn apply_edits(&mut self, edits: &[MeshEdit], cap_tag: Option<&str>) -> Result<()> {
        let mut mesh = mesh_edit(&self.mesh, edits)?;
        if let Some(tag) = cap_tag {
            let caps = edits
                .iter()
                .map(|e| match e {
                    MeshEdit::InsetFace { face, .. } | MeshEdit::ExtrudeFace { face, .. } => {
                        Ok(*face)
                    }
                    _ => Err(Invalid("cap tags require face expansion")),
                })
                .collect::<Result<Vec<_>>>()?;
            let old_count = self.faces.len();
            for i in caps.into_iter().chain(old_count..mesh.faces.len()) {
                let f = &mut mesh.faces[i];
                let mut record = self
                    .provenance
                    .get(f.provenance)
                    .cloned()
                    .ok_or(Invalid("missing edit provenance"))?;
                record.tags.retain(|t| t != tag);
                if i < old_count {
                    record.tags.push(tag.into());
                }
                f.provenance = self.provenance.intern(record)?;
            }
        }
        self.mesh = mesh;
        Ok(())
    }
}

/// Apply a transaction to a copy. A deleted vertex keeps its index reserved
/// until the end of the edit list.
pub fn mesh_edit(mesh: &PolyMesh, edits: &[MeshEdit]) -> Result<PolyMesh> {
    let mut m = mesh.clone();
    m.adjacency()?;
    let mut deleted = BTreeSet::new();
    for edit in edits {
        use MeshEdit::*;
        if !matches!(edit, MoveVertex { .. }) {
            editable(&m)?;
        }
        match *edit {
            AddVertex(p) => m.vertices.push(p),
            MoveVertex { vertex, position } => {
                if deleted.contains(&vertex) {
                    return Err(Invalid("vertex deleted"));
                }
                *m.vertices
                    .get_mut(vertex as usize)
                    .ok_or(Invalid("unknown vertex"))? = position;
                for f in &mut m.faces {
                    if f.vertices.contains(&vertex) {
                        for c in &mut f.corners {
                            c.normal = None;
                        }
                    }
                }
            }
            DeleteVertex(v) => {
                if v as usize >= m.vertices.len()
                    || !deleted.insert(v)
                    || m.faces.iter().any(|f| f.vertices.contains(&v))
                {
                    return Err(Invalid("referenced or missing vertex"));
                }
            }
            DeleteFace(i) => {
                if i >= m.faces.len() {
                    return Err(Invalid("unknown face"));
                }
                m.faces.remove(i);
            }
            SplitEdge { edge: (a, b), t } => split(&mut m, edge_key(a, b), t)?,
            ConnectEdge((a, b)) => connect(&mut m, a, b)?,
            ExtrudeFace { face, distance } => expand(&mut m, face, distance, false)?,
            InsetFace { face, width } => expand(&mut m, face, width, true)?,
        }
    }
    let mut ids = vec![0; m.vertices.len()];
    let mut i = 0;
    let mut next = 0;
    m.vertices.retain(|_| {
        let keep = !deleted.contains(&(i as u32));
        ids[i] = next;
        next += u32::from(keep);
        i += 1;
        keep
    });
    for f in &mut m.faces {
        for id in &mut f.vertices {
            *id = ids[*id as usize];
        }
    }
    let adj = m.adjacency()?;
    let remap = |&(a, b): &Edge| {
        if deleted.contains(&a) || deleted.contains(&b) {
            return None;
        }
        let e = edge_key(*ids.get(a as usize)?, *ids.get(b as usize)?);
        adj.incidence.contains_key(&e).then_some(e)
    };
    m.uv_seams = m.uv_seams.iter().filter_map(remap).collect();
    m.hard_edges = m.hard_edges.iter().filter_map(remap).collect();
    m.edge_creases = m
        .edge_creases
        .iter()
        .filter_map(|(e, &s)| remap(e).map(|k| (k, s)))
        .collect();
    m.to_trimesh()?;
    Ok(m)
}
