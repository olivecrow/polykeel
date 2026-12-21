use super::*;
use polykeel_mesh::{EditableMesh, loop_edges};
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
    let mut surface = EditableMesh::from_polygons(mesh)?;
    let mut queue = VecDeque::from([seed]);
    let mut cuts = BTreeMap::<Edge, u32>::new();
    let mut ordered = vec![];
    let mut faces = BTreeMap::<u32, usize>::new();
    let mut boundary = 0;
    while let Some((a, b)) = queue.pop_front() {
        let key = edge_key(a, b);
        if let Some(&from) = cuts.get(&key) {
            if from != a {
                return Err(Invalid("loop_cut reverses direction around this strip"));
            }
            continue;
        }
        let incident = surface.edge_faces(key);
        match incident.len() {
            0 => return Err(Invalid("loop_cut seed is not an edge")),
            1 if allow_boundary => boundary += 1,
            1 => {
                return Err(error(
                    Code::InvalidGeometry,
                    format!(
                        "loop_cut reached boundary edge {a}-{b}; set allow_boundary for an open strip"
                    ),
                ));
            }
            2 => {}
            _ => {
                return Err(error(
                    Code::NonManifold,
                    format!("ambiguous loop_cut at edge {a}-{b}"),
                ));
            }
        }
        for v in [a, b] {
            if surface.surface_neighbors(v).len() > 4 {
                return Err(error(
                    Code::InvalidGeometry,
                    format!("loop_cut stopped at pole vertex {v}"),
                ));
            }
        }
        cuts.insert(key, a);
        ordered.push((a, b));
        let mut previous = None;
        for fi in incident {
            let vertices = surface.face_vertices(fi).unwrap();
            let corner = loop_edges(vertices).position(|e| e == key).unwrap();
            let start = vertices[corner];
            if previous == Some(start) {
                return Err(error(
                    Code::NonManifold,
                    format!("ambiguous loop_cut at edge {a}-{b}"),
                ));
            }
            previous = Some(start);
            if vertices.len() != 4 {
                return Err(error(
                    Code::InvalidGeometry,
                    format!("loop_cut stopped at non-quad face {fi}"),
                ));
            }
            if let Some(&prior) = faces.get(&fi) {
                if prior % 2 != corner % 2 {
                    return Err(Invalid("loop_cut strip crosses itself"));
                }
                continue;
            }
            faces.insert(fi, corner);
            let u = vertices[(corner + 3) % 4];
            let v = vertices[(corner + 2) % 4];
            queue.push_back(if start == a { (u, v) } else { (v, u) });
        }
    }
    if boundary != 0 && boundary != 2 {
        return Err(Invalid("loop_cut needs a ring or two boundary ends"));
    }
    // Keep discovery order for vertex IDs. Direct edits, patch subdivision
    // and quad strips all share the same split, including UVs and edge marks.
    for edge in ordered {
        crate::local_subdivision::split(&mut surface, edge, t)?;
    }
    for (&fi, &corner) in &faces {
        let seed = mesh.faces[fi as usize].vertices[corner];
        let ring = surface.face(fi)?;
        if ring.vertices.len() != 6 {
            return Err(Invalid("loop_cut expected two split sides"));
        }
        let offset = ring.vertices.iter().position(|&v| v == seed).unwrap();
        let child = |order: [usize; 4]| subset(&ring, &order.map(|i| (i + offset) % 6));
        // [a, cut_ab, b, c, cut_cd, d] in the original winding.
        surface.add_face(child([1, 2, 3, 4]))?;
        surface.replace_face(fi, child([0, 1, 4, 5]))?;
    }
    let out = surface.to_polygons()?;
    validate_surface(&out)?;
    Ok(LoopCut {
        mesh: out,
        closed: boundary == 0,
        split_faces: faces.len(),
        added_vertices: cuts.len(),
    })
}
