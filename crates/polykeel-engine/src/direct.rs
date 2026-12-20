//! One lowering for mesh_edit modifiers and resident indexed meshes.
use super::*;
use polykeel_ir::SelectorDomain as Domain;
use polykeel_mesh::{EditableMesh, PolyFace, ProvenanceTable};

pub(crate) struct Direct<'a> {
    pub part: &'a PartId,
    pub node: &'a NodeId,
    pub tags: &'a [String],
    pub material: Option<&'a MaterialSlotId>,
    pub transform: Transform3,
    pub revision: Revision,
    pub snapshot: Option<ContentHash>,
}

impl Direct<'_> {
    pub fn resolve(
        &self,
        m: &EditableMesh<'_>,
        table: &ProvenanceTable,
        target: &EditTarget,
    ) -> Result<(Domain, Vec<u32>)> {
        let (domain, mut ids) = match target {
            EditTarget::Selector(s) => (
                s.domain,
                selector::MeshContext {
                    part: self.part,
                    node: self.node,
                    tags: self.tags,
                    m,
                    provenance: table,
                }
                .local(s, self.transform)?,
            ),
            EditTarget::Snapshot(s) if &s.part == self.part && s.instance.is_none() => {
                selector::indexed_snapshot(
                    m,
                    table,
                    s.element
                        .as_ref()
                        .ok_or_else(|| invalid("missing element"))?,
                )?
            }
            EditTarget::Element(e) if &e.part == self.part && e.instance.is_none() => {
                let d = selector::domain(e.kind);
                let limit = match d {
                    Domain::Vertex => m.next_vertex() as usize,
                    Domain::Edge => m.edge_count(),
                    _ => m.next_face() as usize,
                };
                let hash = match (e.snapshot_hash, self.snapshot) {
                    (_, Some(hash)) => hash,
                    (Some(_), None) => element_hash(
                        k::surface_trimesh(&m.to_polygons()?)?.geometry_hash()?,
                        m.loose_edges().iter(),
                    )?,
                    _ => ContentHash::from_bytes(&[]),
                };
                e.validate_snapshot(self.revision, hash, limit)?;
                if e.indices.iter().any(|&i| match d {
                    Domain::Vertex => m.point(i).is_none(),
                    Domain::Face => m.face_vertices(i).is_none(),
                    _ => false,
                }) {
                    return Err(invalid("deleted element"));
                }
                (d, e.indices.clone())
            }
            _ => return Err(invalid("edit target must address this part")),
        };
        if ids.is_empty() {
            return Err(invalid("empty mesh edit selection"));
        }
        ids.sort_unstable_by(|x, y| y.cmp(x));
        Ok((domain, ids))
    }

    pub fn apply(
        &self,
        m: &mut EditableMesh<'_>,
        table: &mut ProvenanceTable,
        edit: &MeshEdit,
    ) -> Result<()> {
        use MeshEdit::*;
        use k::MeshEdit as K;
        let target = |t: &EditTarget| self.resolve(m, table, t);
        let ids = |t: &EditTarget, d| -> Result<Vec<u32>> {
            let (domain, ids) = target(t)?;
            if domain != d {
                return Err(invalid("wrong edit domain"));
            }
            Ok(ids)
        };
        let edge = |i| m.edge_at(i).ok_or_else(|| invalid("unknown edge"));
        // An endpoint pair already identifies a single edge. Preserve count
        // guards. Mapping guards still need the general incident-face test.
        let endpoints = |t: &EditTarget| {
            if let EditTarget::Selector(s) = t
                && s.domain == Domain::Edge
                && s.guard.as_ref().is_none_or(|g| {
                    g.min_mapping.is_none() && g.allow_split.is_none() && g.allow_merged.is_none()
                })
                && s.scope.is_none()
                && s.nearest.is_none()
                && let SelectorExpr::Geometric(Geometric::Endpoints { vertices: [a, b] }) =
                    s.predicate
            {
                selector::guard_count(s, usize::from(m.has_edge((a, b))))?;
                Ok::<_, PolykeelError>(Some(polykeel_mesh::edge_key(a, b)))
            } else {
                Ok(None)
            }
        };
        let keys = |t: &EditTarget| -> Result<Vec<Edge>> {
            if let Some(e) = endpoints(t)? {
                return Ok(vec![e]);
            }
            ids(t, Domain::Edge)?.into_iter().map(edge).collect()
        };
        let edits: Vec<_> = match edit {
            HeightStamp {
                target: t,
                png_hex,
                center,
                direction,
                up,
                size,
                height,
                falloff,
                midlevel,
                ..
            } => {
                let (domain, ids) = target(t)?;
                let vertices = selector::indexed_vertices(m, domain, &ids)?;
                let (w, h, pixels) = io::height_image(png_hex)?;
                let n = direction
                    .try_normalize()
                    .ok_or_else(|| invalid("zero stamp direction"))?;
                let right = up
                    .cross(n)
                    .try_normalize()
                    .ok_or_else(|| invalid("parallel stamp up"))?;
                let vertical = n.cross(right);
                let mut moves = vec![];
                let mut covered = false;
                for vertex in vertices {
                    let p = m
                        .point(vertex)
                        .ok_or_else(|| invalid("unknown stamp vertex"))?;
                    let q = p - *center;
                    let uv = DVec2::new(q.dot(right), -q.dot(vertical)) / *size + DVec2::splat(0.5);
                    if !uv.is_finite() {
                        return Err(invalid("invalid stamp coordinates"));
                    }
                    let edge = uv.min(DVec2::ONE - uv).min_element();
                    if edge < 0. {
                        continue;
                    }
                    covered = true;
                    let x = uv.x * (w - 1) as f64;
                    let y = uv.y * (h - 1) as f64;
                    let i = x.floor() as usize;
                    let j = y.floor() as usize;
                    let row = |b: usize| {
                        let a = pixels[b * w + i] as f64;
                        a + (pixels[b * w + (i + 1).min(w - 1)] as f64 - a) * x.fract()
                    };
                    let value = (row(j) + (row((j + 1).min(h - 1)) - row(j)) * y.fract()) / 65535.;
                    let fade = if *falloff == 0. {
                        1.
                    } else {
                        (2. * edge / *falloff).min(1.)
                    };
                    let position =
                        p + n * ((*height) * (value - *midlevel) * fade * fade * (3. - 2. * fade));
                    if position != p {
                        moves.push(K::MoveVertex { vertex, position });
                    }
                }
                if !covered {
                    return Err(invalid("height_stamp misses selection"));
                }
                if moves.is_empty() {
                    return Ok(());
                }
                moves
            }
            AddVertex { position, .. } => vec![K::AddVertex(*position)],
            MoveVertex {
                target,
                position,
                translation,
                ..
            } => ids(target, Domain::Vertex)?
                .into_iter()
                .map(|vertex| K::MoveVertex {
                    vertex,
                    position: position.unwrap_or_else(|| {
                        m.point(vertex).unwrap() + translation.unwrap_or_default()
                    }),
                })
                .collect(),
            DeleteVertex {
                target, cascade, ..
            } => ids(target, Domain::Vertex)?
                .into_iter()
                .map(|v| {
                    if cascade.unwrap_or(false) {
                        K::DeleteVertexCascade(v)
                    } else {
                        K::DeleteVertex(v)
                    }
                })
                .collect(),
            AddEdge {
                vertices: [a, b], ..
            } => vec![K::AddEdge((*a, *b))],
            ConnectEdge {
                vertices: [a, b], ..
            } => vec![K::ConnectEdge((*a, *b))],
            SplitEdge { target, t, .. } => keys(target)?
                .into_iter()
                .map(|edge| K::SplitEdge {
                    edge,
                    t: t.unwrap_or(0.5),
                })
                .collect(),
            DeleteEdge {
                target, cascade, ..
            } => vec![K::DeleteEdges {
                edges: keys(target)?,
                cascade: cascade.unwrap_or(false),
            }],
            DissolveEdge { target, .. } => keys(target)?.into_iter().map(K::DissolveEdge).collect(),
            CreateFace { vertices, tags, .. } => {
                let mut record = nodes::record("mesh_edit", tags.clone().unwrap_or_default())?;
                record.owner = self.part.clone();
                vec![K::CreateFace(PolyFace {
                    vertices: vertices.clone(),
                    corners: vec![],
                    material_slot: self
                        .material
                        .cloned()
                        .unwrap_or(MaterialSlotId::new("default")?),
                    face_group: None,
                    provenance: table.intern(record)?,
                })]
            }
            DeleteFace { target, .. } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| K::DeleteFace(i as usize))
                .collect(),
            InsetFace { target, width, .. } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| K::InsetFace {
                    face: i as usize,
                    width: *width,
                })
                .collect(),
            ExtrudeFace {
                target, distance, ..
            } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| K::ExtrudeFace {
                    face: i as usize,
                    distance: *distance,
                })
                .collect(),
            SubdivideSelected {
                target: t,
                levels,
                smooth,
                ..
            } => {
                let levels = *levels as usize;
                if *smooth == Some(true) {
                    let (d, faces) = target(t)?;
                    if !matches!(d, Domain::Face | Domain::FaceGroup) {
                        return Err(invalid("smooth subdivision requires a face selection"));
                    }
                    vec![K::SmoothFaces { faces, levels }]
                } else if let Some(e) = endpoints(t)? {
                    vec![K::SubdivideEdges {
                        edges: vec![e],
                        levels,
                    }]
                } else {
                    let (domain, ids) = target(t)?;
                    vec![match domain {
                        Domain::Face | Domain::FaceGroup => {
                            K::SubdivideFaces { faces: ids, levels }
                        }
                        Domain::Edge => K::SubdivideEdges {
                            edges: ids.into_iter().map(edge).collect::<Result<_>>()?,
                            levels,
                        },
                        _ => return Err(invalid("subdivide_selected requires faces or edges")),
                    }]
                }
            }
            Transform {
                target: t,
                translation,
                rotation_xyzw,
                scale,
                pivot,
                space,
                ..
            } => {
                let (domain, ids) = target(t)?;
                let matrix = if *space == Some(Space::World) {
                    self.transform.matrix()?
                } else {
                    DMat4::IDENTITY
                };
                let inverse = matrix.inverse();
                let pivot = pivot.unwrap_or_default();
                selector::indexed_vertices(m, domain, &ids)?
                    .into_iter()
                    .map(|vertex| {
                        let p = matrix.transform_point3(m.point(vertex).unwrap());
                        let p = pivot
                            + rotation_xyzw.unwrap_or(DQuat::IDENTITY)
                                * (scale.unwrap_or(DVec3::ONE) * (p - pivot))
                            + translation.unwrap_or_default();
                        K::MoveVertex {
                            vertex,
                            position: inverse.transform_point3(p),
                        }
                    })
                    .collect()
            }
            Tag {
                target: t,
                tag,
                remove,
                ..
            } => {
                let (domain, ids) = target(t)?;
                let targets: BTreeSet<_> =
                    if matches!(domain, Domain::Face | Domain::FaceGroup | Domain::Feature) {
                        ids.into_iter().collect()
                    } else {
                        selector::indexed_vertices(m, domain, &ids)?
                            .into_iter()
                            .flat_map(|v| m.incident_faces(v).iter().copied())
                            .collect()
                    };
                for i in targets {
                    k::set_face_tag(m, table, i, tag, !remove.unwrap_or(false))?;
                }
                return Ok(());
            }
        };
        let cap_tag = match edit {
            ExtrudeFace { tag, .. } | InsetFace { tag, .. } => tag.as_deref(),
            _ => None,
        };
        k::apply_tracked_edits(m, table, &edits, cap_tag)
    }
}
