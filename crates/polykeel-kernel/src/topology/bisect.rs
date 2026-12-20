use super::*;
use crate::subdivision::mix;
use polykeel_core::{Aabb3, Tolerance};
use polykeel_mesh::Adjacency;

/// A local-space plane. Positive points lie in the direction of the normal.
#[derive(Clone, Copy, Debug)]
pub struct Bisect<'a> {
    pub point: DVec3,
    pub normal: DVec3,
    pub keep_positive: bool,
    pub keep_coplanar: bool,
    pub cap: bool,
    pub cap_material: Option<&'a MaterialSlotId>,
    pub tag: Option<&'a str>,
}

struct Cut<'a> {
    input: &'a Generated,
    out: Generated,
    distance: Vec<f64>,
    // Positions are shared by incident faces. Attributes are face-varying.
    crossings: BTreeMap<Edge, u32>,
}

impl Cut<'_> {
    fn intersection(&mut self, a: u32, b: u32, t: f64) -> u32 {
        *self.crossings.entry(edge_key(a, b)).or_insert_with(|| {
            self.out
                .point(self.input.vertices[a as usize].lerp(self.input.vertices[b as usize], t))
        })
    }

    fn clip(&mut self, src: &PolyFace) -> Result<()> {
        let mut face = PolyFace {
            vertices: vec![],
            corners: vec![],
            ..src.clone()
        };
        for (i, &a) in src.vertices.iter().enumerate() {
            let j = (i + 1) % src.vertices.len();
            let b = src.vertices[j];
            let (da, db) = (self.distance[a as usize], self.distance[b as usize]);
            if da >= 0. {
                face.vertices.push(a);
                if let Some(c) = src.corners.get(i) {
                    face.corners.push(c.clone());
                }
            }
            if (da > 0. && db < 0.) || (da < 0. && db > 0.) {
                let t = da / (da - db);
                face.vertices.push(self.intersection(a, b, t));
                if !src.corners.is_empty() {
                    let (x, y) = (&src.corners[i], &src.corners[j]);
                    let mut c = mix(x, y, t);
                    // Sparse channels use the same defaults as PolyMesh::to_trimesh.
                    if x.color.is_some() != y.color.is_some() {
                        let a = x.color.unwrap_or([1.; 4]);
                        let b = y.color.unwrap_or([1.; 4]);
                        c.color = Some(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t as f32));
                    }
                    if x.normal.is_some() || y.normal.is_some() {
                        let flat = normal(&self.input.vertices, &src.vertices)?;
                        c.normal = x
                            .normal
                            .unwrap_or(flat)
                            .lerp(y.normal.unwrap_or(flat), t)
                            .try_normalize();
                    }
                    face.corners.push(c);
                }
            }
        }
        if face.vertices.len() >= 3 {
            let mut origin = self
                .input
                .provenance
                .get(src.provenance)
                .ok_or_else(|| error(Code::ProvenanceIncomplete, "missing split face provenance"))?
                .clone();
            if origin.mapping_quality == MappingQuality::Exact {
                origin.mapping_quality = MappingQuality::Traced;
            }
            origin.mapping_shape = match origin.mapping_shape {
                MappingShape::OneToOne | MappingShape::Split => MappingShape::Split,
                _ => MappingShape::ManyToMany,
            };
            face.provenance = self.out.provenance.intern(origin)?;
            self.out.mesh.faces.push(face);
        }
        Ok(())
    }

    fn sides(&mut self, keep_coplanar: bool) -> Result<()> {
        let mut triangulate = BTreeSet::new();
        for (i, f) in self.input.faces.iter().enumerate() {
            let positive = f.vertices.iter().any(|&v| self.distance[v as usize] > 0.);
            let negative = f.vertices.iter().any(|&v| self.distance[v as usize] < 0.);
            if !negative {
                if positive || keep_coplanar {
                    self.out.mesh.faces.push(f.clone());
                }
            } else if positive {
                // Preserve triangles and convex planar quads as polygons. Use
                // the existing surface triangles when one clip could split a
                // concave face into disconnected pieces, or the quad is warped.
                if needs_triangles(&self.input.vertices, f) {
                    triangulate.insert(i);
                } else {
                    self.clip(f)?;
                }
            }
        }
        if !triangulate.is_empty() {
            for tri in surface_trimesh(self.input)?.sources {
                let i = tri.face as usize;
                if triangulate.contains(&i) {
                    self.clip(&subset(
                        &self.input.faces[i],
                        &tri.corners.map(|k| k as usize),
                    ))?;
                }
            }
        }
        if self.out.faces.is_empty() {
            return Err(Invalid(
                "bisect would remove every face; change keep or plane",
            ));
        }
        Ok(())
    }

    // Do not fill unrelated holes, including an existing boundary on the plane.
    fn is_cut(&self, edge: Edge, before: &Adjacency) -> bool {
        let (a, b) = edge;
        let on = |v: u32| self.distance.get(v as usize).is_none_or(|d| *d == 0.);
        if !on(a) || !on(b) {
            return false;
        }
        if a as usize >= self.distance.len() || b as usize >= self.distance.len() {
            return true;
        }
        // A diagonal cut can join two old vertices without creating either endpoint.
        let Some(hs) = before.incidence.get(&edge) else {
            return true;
        };
        if hs.len() != 2 {
            return false;
        }
        let sides = hs
            .iter()
            .flat_map(|&h| &self.input.faces[before.half_edges[h].face].vertices)
            .map(|&v| self.distance[v as usize]);
        sides.clone().any(|d| d > 0.) && sides.into_iter().any(|d| d < 0.)
    }

    fn caps(
        &mut self,
        before: &Adjacency,
        sides: &Adjacency,
        plane: Bisect,
        outward: DVec3,
        legacy_snapshot: bool,
    ) -> Result<()> {
        // Reverse the directed surviving half-edges. A simple cycle has one
        // predecessor and one successor at every vertex.
        let mut next = BTreeMap::new();
        let mut incoming = BTreeSet::new();
        for (&edge, hs) in &sides.incidence {
            if !self.is_cut(edge, before) || hs.len() != 1 {
                continue;
            }
            let h = &sides.half_edges[hs[0]];
            let (a, b) = (sides.half_edges[h.next].vertex, h.vertex);
            if next
                .insert(a, (b, h.face, sides.half_edges[h.next].corner))
                .is_some()
                || !incoming.insert(b)
            {
                return Err(Invalid("branched cut; move the plane or disable cap"));
            }
        }
        let u = unit(outward.cross(if outward.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::X
        }))?;
        let v = outward.cross(u);
        let channels = if legacy_snapshot {
            authored_channels(&self.out)
        } else {
            BTreeSet::new()
        };
        let mut rings: Vec<Vec<DVec2>> = vec![];
        while let Some((&start, &(_, adjacent, _))) = next.first_key_value() {
            let mut face = new_face(
                &mut self.out,
                adjacent,
                "bisect",
                "cut",
                plane.cap_material,
                plane.tag,
            )?;
            let mut ring = vec![];
            let mut a = start;
            loop {
                let (b, side, idx) = next
                    .remove(&a)
                    .ok_or(Invalid("open cut; disable cap or close the source"))?;
                let p = self.out.vertices[a as usize] - plane.point;
                let uv = DVec2::new(p.dot(u), p.dot(v));
                ring.push(uv);
                face.vertices.push(a);
                face.corners.push(if legacy_snapshot {
                    corner(&channels, uv, None)
                } else {
                    let src = self.out.faces[side].corners.get(idx);
                    CornerAttr {
                        uvs: src.map(|c| c.uvs.clone()).unwrap_or_default(),
                        color: src.and_then(|c| c.color),
                        normal: None,
                    }
                });
                self.out.mesh.hard_edges.insert(edge_key(a, b));
                if !channels.is_empty() {
                    self.out.mesh.uv_seams.insert(edge_key(a, b));
                }
                a = b;
                if a == start {
                    break;
                }
            }
            if ring.len() < 3
                || normal(&self.out.vertices, &face.vertices)?.dot(outward) <= 0.
                || rings
                    .iter()
                    .any(|r| !polykeel_mesh::Profile2D::rings_disjoint(r, &ring))
            {
                return Err(Invalid(
                    "cap requires disjoint, outward-oriented simple cut loops",
                ));
            }
            rings.push(ring);
            self.out.mesh.faces.push(face);
        }
        Ok(())
    }

    fn finish(mut self, sides: &Adjacency) -> Result<Generated> {
        // Keep flags only on surviving edge fragments, then densely remap all
        // vertex-indexed data in stable source order (including exceptional roles).
        let child = |edge: Edge| {
            let e = if let Some(&split) = self.crossings.get(&edge) {
                let keep = if self.distance[edge.0 as usize] > 0. {
                    edge.0
                } else {
                    edge.1
                };
                edge_key(keep, split)
            } else {
                edge
            };
            sides.incidence.contains_key(&e).then_some(e)
        };
        let mesh = &mut self.out.mesh;
        mesh.hard_edges
            .extend(self.input.hard_edges.iter().copied().filter_map(child));
        mesh.uv_seams
            .extend(self.input.uv_seams.iter().copied().filter_map(child));
        for (&edge, &weight) in &self.input.edge_creases {
            if let Some(e) = child(edge) {
                mesh.edge_creases.insert(e, weight);
            }
        }
        let mut ids = vec![u32::MAX; mesh.vertices.len()];
        for &v in mesh.faces.iter().flat_map(|f| &f.vertices) {
            ids[v as usize] = 0;
        }
        for (i, p) in std::mem::take(&mut mesh.vertices).into_iter().enumerate() {
            if ids[i] != u32::MAX {
                ids[i] = mesh.vertices.len() as u32;
                mesh.vertices.push(p);
                if let Some(&origin) = self.input.vertex_provenance.get(&(i as u32)) {
                    self.out.vertex_provenance.insert(ids[i], origin);
                }
            }
        }
        for v in mesh.faces.iter_mut().flat_map(|f| &mut f.vertices) {
            *v = ids[*v as usize];
        }
        let remap = |(a, b): Edge| (ids[a as usize], ids[b as usize]);
        for flags in [&mut mesh.hard_edges, &mut mesh.uv_seams] {
            *flags = std::mem::take(flags).into_iter().map(remap).collect();
        }
        mesh.edge_creases = std::mem::take(&mut mesh.edge_creases)
            .into_iter()
            .map(|(e, w)| (remap(e), w))
            .collect();
        validate_surface(mesh)?;
        Ok(self.out)
    }
}

fn needs_triangles(points: &[DVec3], face: &PolyFace) -> bool {
    let [a, b, c, d] = face.vertices[..] else {
        return face.vertices.len() > 4;
    };
    let p = [a, b, c, d].map(|i| points[i as usize]);
    let n = (p[1] - p[0]).cross(p[2] - p[0]);
    warped(points, face)
        || (0..4).any(|i| {
            (p[(i + 1) % 4] - p[i])
                .cross(p[(i + 2) % 4] - p[(i + 1) % 4])
                .dot(n)
                <= 0.
        })
}

/// Clip one side. Cuts share vertices, never corner values. Cap only newly
/// exposed loops. Reject stale UV indices before any topology change.
pub fn bisect(input: &Generated, plane: Bisect) -> Result<Generated> {
    bisect_compat(input, plane, false)
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn bisect_compat(input: &Generated, plane: Bisect, legacy_snapshot: bool) -> Result<Generated> {
    let before = input.adjacency()?;
    if !plane.point.is_finite()
        || (!plane.cap && (plane.cap_material.is_some() || plane.tag.is_some()))
    {
        return Err(Invalid("invalid bisect point or cap options"));
    }
    let inward = unit(plane.normal)? * if plane.keep_positive { 1. } else { -1. };
    let eps =
        Tolerance::default().at(Aabb3::from_points(&input.vertices).map_or(0., Aabb3::diagonal));
    let distance: Vec<_> = input
        .vertices
        .iter()
        .map(|&p| {
            let d = inward.dot(p - plane.point);
            if d.abs() <= eps { 0. } else { d }
        })
        .collect();
    if distance.iter().any(|d| !d.is_finite()) {
        return Err(PolykeelError::NonFinite);
    }
    if distance.iter().all(|&d| d >= 0.)
        && (plane.keep_coplanar
            || !input
                .faces
                .iter()
                .any(|f| f.vertices.iter().all(|&v| distance[v as usize] == 0.)))
    {
        return Ok(input.clone());
    }
    editable(input)?;
    let mut cut = Cut {
        input,
        out: Generated {
            mesh: PolyMesh {
                vertices: input.vertices.clone(),
                anchors: input.anchors.clone(),
                ..Default::default()
            },
            provenance: input.provenance.clone(),
            ..Default::default()
        },
        distance,
        crossings: BTreeMap::new(),
    };
    cut.sides(plane.keep_coplanar)?;
    let sides = cut.out.adjacency()?;
    if plane.cap {
        cut.caps(&before, &sides, plane, -inward, legacy_snapshot)?;
    }
    cut.finish(&sides)
}
