//! Preflight one cut on plain triangle fans. Non-manifold fans, authored
//! attributes, unusual corners and any numerical uncertainty fall back to
//! the general transaction before a single record is written.
use super::*;
use polykeel_mesh::{EdgeFlags, validate_quad};

pub(crate) struct Cut {
    points: Vec<DVec3>,
    transitions: Vec<(u32, PolyFace)>,
    children: Option<(u32, Vec<PolyFace>)>,
}

impl Cut {
    pub(crate) fn edge(m: &Surface<'_>, e: Edge, t: f64) -> Option<Self> {
        if !(0. < t && t < 1.) {
            return None;
        }
        Self::plan(m, &[e], t, None)
    }

    pub(crate) fn face(m: &Surface<'_>, id: u32) -> Option<Self> {
        let f = m.face(id).ok()?;
        if f.vertices.len() != 3 || !f.corners.is_empty() {
            return None;
        }
        let mut edges: Vec<_> = loop_edges(&f.vertices).collect();
        edges.sort_unstable();
        Self::plan(m, &edges, 0.5, Some((id, f)))
    }

    fn plan(
        m: &Surface<'_>,
        edges: &[Edge],
        t: f64,
        parent: Option<(u32, PolyFace)>,
    ) -> Option<Self> {
        if m.has_authored_uvs() || m.check_topology_edit().is_err() {
            return None;
        }
        let first = m.next_vertex();
        first.checked_add(edges.len() as u32)?;
        if parent.is_some() {
            m.next_face().checked_add(3)?;
        }
        let mut points = Vec::with_capacity(edges.len());
        let mut transitions = Vec::with_capacity(edges.len().max(2));
        for &(a, b) in edges {
            let key = edge_key(a, b);
            if a == b || m.flags(key) != EdgeFlags::default() {
                return None;
            }
            let fan = m.edge_faces(key);
            if !(1..=2).contains(&fan.len()) {
                return None;
            }
            let p = m.point(a)?.lerp(m.point(b)?, t);
            if !p.is_finite() {
                return None;
            }
            let mid = first + points.len() as u32;
            points.push(p);
            let mut last = None;
            for fi in fan {
                let ring = m.face_vertices(fi)?;
                if ring.len() != 3 || ring[0] == ring[1] || ring[1] == ring[2] || ring[2] == ring[0]
                {
                    return None;
                }
                let i = loop_edges(ring).position(|e| e == key)?;
                let forward = ring[i] == a;
                if last == Some(forward) {
                    return None;
                }
                last = Some(forward);
                if parent.as_ref().is_some_and(|(id, _)| *id == fi) {
                    continue;
                }
                if transitions.iter().any(|(id, _)| *id == fi) {
                    return None;
                }
                let mut f = m.face(fi).ok()?;
                if !f.corners.is_empty() {
                    return None;
                }
                f.vertices.insert(i + 1, mid);
                transitions.push((fi, f));
            }
        }
        let at = |v: u32| {
            if v >= first {
                points[(v - first) as usize]
            } else {
                m.point(v).unwrap()
            }
        };
        // A single edge has at most two neighbors, a triangle at most three.
        let mut scratch = [[DVec3::ZERO; 4]; 3];
        let quads = scratch.get_mut(..transitions.len())?;
        for (quad, (_, f)) in quads.iter_mut().zip(&transitions) {
            let [a, b, c, d] = f.vertices[..] else {
                return None;
            };
            *quad = [a, b, c, d].map(at);
        }
        if !quads.is_empty() {
            let extent = polykeel_core::Aabb3::from_points(quads.as_flattened())?.diagonal();
            let tolerance = polykeel_core::Tolerance::default().at(extent);
            for &quad in quads.iter() {
                validate_quad(quad, tolerance).ok()?;
            }
        }
        let children = if let Some((id, face)) = parent {
            let mut ring = face.clone();
            ring.vertices.clear();
            for (&v, e) in face.vertices.iter().zip(loop_edges(&face.vertices)) {
                ring.vertices
                    .extend([v, first + edges.binary_search(&e).ok()? as u32]);
            }
            let parts = children(&face, ring, None);
            for part in &parts {
                let [a, b, c] = part.vertices[..] else {
                    return None;
                };
                edit::validate_local_triangle([a, b, c].map(at), id).ok()?;
            }
            Some((id, parts))
        } else {
            None
        };
        Some(Self {
            points,
            transitions,
            children,
        })
    }

    pub(crate) fn publish(
        mut self,
        m: &mut Surface<'_>,
        table: Option<&mut ProvenanceTable>,
    ) -> Result<()> {
        if let Some((_, children)) = &mut self.children
            && let Some(table) = table
        {
            let mut record = table
                .get(children[0].provenance)
                .cloned()
                .ok_or(Invalid("missing provenance"))?;
            edit::mark_split(&mut record);
            let id = table.intern(record)?;
            for f in children {
                f.provenance = id;
            }
        }
        // Fresh IDs cannot conflict with an existing loop. All bounds, fans,
        // point values, child geometry and provenance have already passed.
        for p in self.points {
            m.add_vertex(p)?;
        }
        for (id, f) in self.transitions {
            m.replace_face(id, f)?;
        }
        if let Some((id, mut parts)) = self.children {
            let first = parts.remove(0);
            for part in parts {
                m.add_face(part)?;
            }
            m.replace_face(id, first)?;
        }
        Ok(())
    }
}
