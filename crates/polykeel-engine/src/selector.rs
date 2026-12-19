use super::*;
use SelectorDomain as Domain;
use polykeel_mesh::{MappingQuality as Quality, MappingShape as Shape, ProvenanceRecord};

#[derive(Clone, Debug, Serialize)]
pub struct EdgeSelectionStats {
    pub convex: usize,
    pub concave: usize,
    pub boundary: usize,
    pub min_length: f64,
    pub suggested_max_width: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_stats: Option<EdgeSelectionStats>,
    pub part: String,
    pub domain: SelectorDomain,
    pub indices: Vec<u32>,
    pub snapshot_hash: ContentHash,
}
impl EdgeSelectionStats {
    fn measure(
        adj: &polykeel_mesh::Adjacency,
        points: &[DVec3],
        ids: &[u32],
        winding: f64,
        normal: impl Fn(usize) -> DVec3,
    ) -> Option<Self> {
        if ids.is_empty() {
            return None;
        }
        let hs = &adj.half_edges;
        let mut stats = Self {
            convex: 0,
            concave: 0,
            boundary: 0,
            min_length: f64::INFINITY,
            suggested_max_width: f64::INFINITY,
        };
        let point = |v: u32| points[v as usize];
        let mut selected = ids.iter().copied().peekable();
        for (i, fan) in adj.incidence.values().enumerate() {
            if selected.next_if_eq(&(i as u32)).is_none() {
                continue;
            }
            let h = &hs[fan[0]];
            let edge = point(hs[h.next].vertex) - point(h.vertex);
            let len = edge.length();
            stats.min_length = stats.min_length.min(len);
            stats.suggested_max_width = stats.suggested_max_width.min(0.45 * len);
            if fan.len() == 1 {
                stats.boundary += 1;
            }
            if let [a, b] = fan[..] {
                let turn = winding * dihedral(normal(hs[a].face), normal(hs[b].face), edge);
                stats.convex += usize::from(turn > 1e-9);
                stats.concave += usize::from(turn < -1e-9);
            }
            for &i in fan {
                let next = &hs[hs[i].next];
                let d = point(hs[next.next].vertex) - point(next.vertex);
                let clearance = d.cross(edge).length() / len;
                if clearance > 1e-9 {
                    stats.suggested_max_width = stats.suggested_max_width.min(clearance * 0.45);
                }
            }
            if selected.peek().is_none() {
                break;
            }
        }
        Some(stats)
    }
    pub fn snapshot(m: &PolyMesh, domain: Domain, ids: &[u32]) -> Result<Option<Self>> {
        if domain != Domain::Edge {
            return Ok(None);
        }
        Ok(Self::measure(&m.adjacency()?, &m.vertices, ids, 1., |i| {
            area_vector(&m.vertices, &m.faces[i].vertices)
        }))
    }
}
fn area_vector(points: &[DVec3], vertices: &[u32]) -> DVec3 {
    let p = points[vertices[0] as usize];
    vertices[1..]
        .windows(2)
        .map(|v| (points[v[0] as usize] - p).cross(points[v[1] as usize] - p))
        .sum()
}
fn dihedral(a: DVec3, b: DVec3, edge: DVec3) -> f64 {
    a.normalize_or_zero()
        .cross(b.normalize_or_zero())
        .dot(edge.normalize_or_zero())
}
pub fn edges(m: &PolyMesh) -> Result<Vec<Edge>> {
    Ok(m.adjacency()?.incidence.into_keys().collect())
}
pub fn vertices(m: &PolyMesh, domain: Domain, ids: &[u32]) -> Result<BTreeSet<u32>> {
    let mut vs = BTreeSet::new();
    match domain {
        Domain::Edge => {
            let e = edges(m)?;
            for &i in ids {
                let (a, b) = e[i as usize];
                vs.extend([a, b]);
            }
        }
        Domain::Face | Domain::Feature | Domain::FaceGroup => {
            for &i in ids {
                vs.extend(&m.faces[i as usize].vertices);
            }
        }
        Domain::Vertex => vs.extend(ids),
        _ => {
            if !ids.is_empty() {
                vs.extend(0..m.vertices.len() as u32)
            }
        }
    }
    Ok(vs)
}
pub fn domain(k: ElementKind) -> Domain {
    match k {
        ElementKind::Edge => Domain::Edge,
        ElementKind::Face => Domain::Face,
        ElementKind::Vertex => Domain::Vertex,
    }
}
pub fn count(m: &PolyMesh, d: Domain) -> Result<usize> {
    Ok(match d {
        Domain::Vertex => m.vertices.len(),
        Domain::Edge => edges(m)?.len(),
        Domain::Face | Domain::Feature | Domain::FaceGroup => m.faces.len(),
        Domain::Anchor => m.anchors.len(),
        _ => 1,
    })
}
pub fn snapshot(m: &k::Generated, e: &SnapshotElement) -> Result<(Domain, Vec<u32>)> {
    let (d, i) = match e {
        SnapshotElement::Vertex(i) => (Domain::Vertex, *i),
        SnapshotElement::Face(i) => (Domain::Face, *i),
        SnapshotElement::Edge(i) => (Domain::Edge, *i),
        _ => {
            let ids: Vec<_> = m
                .faces
                .iter()
                .enumerate()
                .filter(|(_, f)| {
                    m.provenance.get(f.provenance).is_some_and(|r| match e {
                        SnapshotElement::Tag(t) => r.tags.contains(t),
                        SnapshotElement::Feature(fid) => r.origin == *fid,
                        _ => false,
                    })
                })
                .map(|(i, _)| i as u32)
                .collect();
            if ids.is_empty() {
                return Err(invalid("snapshot feature not found"));
            }
            return Ok((Domain::Face, ids));
        }
    };
    if i as usize >= count(m, d)? {
        return Err(invalid("snapshot element out of range"));
    }
    Ok((d, vec![i]))
}
fn guard_failure(reason: impl std::fmt::Display) -> PolykeelError {
    error(
        DiagnosticCode::SelectorGuardFailed,
        format!("SelectorGuardFailed: {reason}"),
    )
}
fn guard_count(ast: &SelectorAst, n: usize) -> Result<()> {
    let n = n as u64;
    if let Some(expected) = ast.guard.as_ref().and_then(|g| g.expected_count.as_ref()) {
        let pass = match expected {
            ExpectedCount::Exact(x) => *x == n,
            ExpectedCount::Range { min, max } => (*min..=*max).contains(&n),
        };
        if !pass {
            return Err(guard_failure(format!("expected {expected:?}, got {n}")));
        }
    }
    Ok(())
}
fn guard_mapping(g: &SelectorGuard, r: &ProvenanceRecord) -> Result<()> {
    if matches!(
        (g.min_mapping, r.mapping_quality),
        (
            Some(MappingQuality::Exact),
            Quality::Traced | Quality::Projected
        ) | (Some(MappingQuality::Traced), Quality::Projected)
    ) || g.allow_split == Some(false)
        && matches!(r.mapping_shape, Shape::Split | Shape::ManyToMany)
        || g.allow_merged == Some(false)
            && matches!(r.mapping_shape, Shape::Merged | Shape::ManyToMany)
    {
        return Err(guard_failure(format!(
            "unacceptable mapping for {}",
            r.origin
        )));
    }
    Ok(())
}
fn inside(b: Aabb3, a: Aabb3) -> bool {
    b.min.cmpge(a.min).all() && b.max.cmple(a.max).all()
}
fn range(v: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|x| v >= x) && max.is_none_or(|x| v <= x)
}
pub fn uses_world(s: &SelectorAst) -> bool {
    fn spatial(e: &SelectorExpr) -> bool {
        match e {
            SelectorExpr::Geometric(Geometric::Bounds { .. } | Geometric::Exposed { .. })
            | SelectorExpr::Relational(_) => true,
            SelectorExpr::And(items) | SelectorExpr::Or(items) => items.iter().any(spatial),
            SelectorExpr::Not(child) => spatial(child),
            _ => false,
        }
    }
    s.space == Some(Space::World)
        || s.scope.as_ref().is_some_and(|s| s.bounds.is_some())
        || spatial(&s.predicate)
}
pub struct Context<'a> {
    pub part: &'a PartId,
    pub node: &'a NodeId,
    pub tags: &'a [String],
    pub m: &'a k::Generated,
}
struct Candidate<'a> {
    faces: Vec<usize>,
    edge: Option<Edge>,
    id: &'a str,
    points: Vec<DVec3>,
}
struct Scope<'a> {
    maxima: std::cell::RefCell<BTreeMap<[u64; 3], f64>>,
    ctx: Context<'a>,
    to_world: DMat4,
    winding: f64,
    points: Vec<DVec3>,
    normals: Vec<DVec3>,
    world: Option<(&'a WorldAssembly, &'a PlacedPart)>,
}
impl Scope<'_> {
    fn test(&self, c: &Candidate<'_>, pred: &SelectorExpr) -> Result<bool> {
        let m = self.ctx.m;
        let face = |i: usize| &m.faces[i];
        let bounds = || Aabb3::from_points(&c.points).ok_or_else(|| invalid("empty selection"));
        let world_bounds = || {
            Aabb3::from_points(
                &c.points
                    .iter()
                    .map(|&p| self.to_world.transform_point3(p))
                    .collect::<Vec<_>>(),
            )
            .ok_or_else(|| invalid("empty selection"))
        };
        let turn = || match c.faces[..] {
            [a, b] if c.edge.is_some() => {
                self.winding * dihedral(self.normals[a], self.normals[b], c.points[1] - c.points[0])
            }
            _ => 0.,
        };
        Ok(match pred {
            SelectorExpr::And(items) => {
                for item in items {
                    if !self.test(c, item)? {
                        return Ok(false);
                    }
                }
                true
            }
            SelectorExpr::Or(items) => {
                for item in items {
                    if self.test(c, item)? {
                        return Ok(true);
                    }
                }
                false
            }
            SelectorExpr::Not(item) => !self.test(c, item)?,
            SelectorExpr::Semantic(s) => {
                let source = |r: &ProvenanceRecord, id: &str| {
                    r.operation == id
                        || r.tags
                            .iter()
                            .any(|t| t.strip_prefix("generated_by:") == Some(id))
                };
                let direct =
                    s.id.as_ref()
                        .is_none_or(|id| id == c.id || id == self.ctx.part.as_str())
                        && s.tag.as_ref().is_none_or(|t| self.ctx.tags.contains(t))
                        && s.generated_by.as_ref().is_none_or(|n| n == self.ctx.node)
                        && s.role.is_none()
                        && s.origin.is_none()
                        && s.material.is_none()
                        && s.face_group.is_none();
                direct
                    || c.faces.iter().any(|&i| {
                        let f = face(i);
                        let r = m.provenance.get(f.provenance);
                        s.id.as_ref().is_none_or(|x| {
                            x == c.id
                                || x == self.ctx.part.as_str()
                                || r.is_some_and(|r| r.origin.as_str() == x)
                                || f.face_group.as_ref().is_some_and(|g| g.as_str() == x)
                        }) && s.tag.as_ref().is_none_or(|t| {
                            self.ctx.tags.contains(t) || r.is_some_and(|r| r.tags.contains(t))
                        }) && s
                            .role
                            .as_ref()
                            .is_none_or(|x| r.is_some_and(|r| r.role == *x))
                            && s.origin.as_ref().is_none_or(|x| {
                                r.is_some_and(|r| r.origin.as_str() == x || source(r, x))
                            })
                            && s.generated_by.as_ref().is_none_or(|n| {
                                n == self.ctx.node || r.is_some_and(|r| source(r, n.as_str()))
                            })
                            && s.material.as_ref().is_none_or(|x| *x == f.material_slot)
                            && s.face_group
                                .as_ref()
                                .is_none_or(|x| Some(x) == f.face_group.as_ref())
                    })
            }
            SelectorExpr::Geometric(g) => match g {
                Geometric::NormalWithin { normal, angle_deg } => c.faces.iter().any(|&i| {
                    self.normals[i].normalize_or_zero().dot(normal.normalize())
                        >= angle_deg.to_radians().cos() - 1e-10
                }),
                Geometric::Top { axis, tolerance } => {
                    let axis = axis.unwrap_or(DVec3::Y).normalize();
                    let top = *self
                        .maxima
                        .borrow_mut()
                        .entry(axis.to_array().map(f64::to_bits))
                        .or_insert_with(|| {
                            self.points
                                .iter()
                                .map(|p| p.dot(axis))
                                .fold(f64::NEG_INFINITY, f64::max)
                        });
                    (c.faces.len() != 1
                        || c.edge.is_some()
                        || c.points.len() < 3
                        || self.normals[c.faces[0]].dot(axis) > 0.)
                        && c.points
                            .iter()
                            .all(|p| p.dot(axis) >= top - tolerance.unwrap_or(1e-6))
                }
                Geometric::Sharp { min_angle_deg } => {
                    c.edge.is_some()
                        && c.faces.len() == 2
                        && self.normals[c.faces[0]]
                            .angle_between(self.normals[c.faces[1]])
                            .to_degrees()
                            + 1e-10
                            >= min_angle_deg.unwrap_or(30.)
                }
                Geometric::Boundary {} => c.edge.is_some() && c.faces.len() == 1,
                Geometric::Convex {} => turn() > 1e-9,
                Geometric::Concave {} => turn() < -1e-9,
                Geometric::CutBoundary { tag } => {
                    let cut = |i| {
                        m.provenance
                            .get(face(i).provenance)
                            .filter(|r| r.role == "cut")
                    };
                    c.edge.is_some()
                        && c.faces.len() == 2
                        && cut(c.faces[0]).xor(cut(c.faces[1])).is_some_and(|r| {
                            tag.as_deref().is_none_or(|tag| {
                                r.tags
                                    .iter()
                                    .any(|t| t.strip_prefix("cut_tag:") == Some(tag))
                            })
                        })
                }
                Geometric::Area { min, max } => range(
                    c.faces
                        .iter()
                        .map(|&i| self.normals[i].length() * 0.5)
                        .sum(),
                    *min,
                    *max,
                ),
                Geometric::Length { min, max } => range(bounds()?.diagonal(), *min, *max),
                Geometric::Bounds { bounds: b, mode } => {
                    if *mode == Some(BoundsMode::Intersects) {
                        spatial::overlaps(world_bounds()?, *b)
                    } else {
                        inside(world_bounds()?, *b)
                    }
                }
                Geometric::Exposed {
                    direction,
                    tolerance,
                } => {
                    let axis = direction
                        .unwrap_or_else(|| {
                            c.faces.first().map_or(DVec3::Y, |&i| {
                                self.to_world
                                    .inverse()
                                    .transpose()
                                    .transform_vector3(self.normals[i])
                            })
                        })
                        .normalize_or_zero();
                    let start = world_bounds()?.center() + axis * tolerance.unwrap_or(1e-5);
                    self.world.is_none_or(|(w, _)| {
                        w.scene.tlas.raycast_world(start, axis, 1e12).is_none()
                    })
                }
                Geometric::Crease { min, max } => c
                    .edge
                    .and_then(|e| m.edge_creases.get(&e))
                    .is_some_and(|w| range(*w, *min, *max)),
                Geometric::HardEdge {} => c.edge.is_some_and(|e| m.hard_edges.contains(&e)),
                Geometric::UvSeam {} => c.edge.is_some_and(|e| m.uv_seams.contains(&e)),
            },
            SelectorExpr::Relational(r) => {
                let (w, p) = self
                    .world
                    .ok_or_else(|| invalid("relational predicate requires assembly"))?;
                let (Relational::SupportedBy { target }
                | Relational::AttachedTo { target }
                | Relational::AdjacentTo { target, .. }
                | Relational::Inside { target }
                | Relational::Near { target, .. }) = r;
                let targets = match target {
                    RelationalTarget::Part(id) => vec![id.to_string()],
                    RelationalTarget::Selector(s) => {
                        select(w, s)?.into_iter().map(|v| v.part).collect()
                    }
                };
                let b = world_bounds()?;
                targets.iter().any(|id| {
                    let Some(part) = w.parts.get(id) else {
                        return false;
                    };
                    let q = w.placed(part);
                    if p.key == q.key {
                        return false;
                    }
                    let distance = || {
                        ((q.world_aabb.min - b.max).max(b.min - q.world_aabb.max))
                            .max(DVec3::ZERO)
                            .length()
                    };
                    match r {
                        Relational::SupportedBy { .. } => w
                            .scene
                            .relations
                            .supports
                            .get(&p.key)
                            .is_some_and(|a| a.contains(&q.key)),
                        Relational::AttachedTo { .. } => {
                            w.attachments.contains(&(p.key.clone(), q.key.clone()))
                        }
                        Relational::Inside { .. } => inside(b, q.world_aabb),
                        Relational::AdjacentTo { tolerance, .. } => {
                            distance() <= tolerance.unwrap_or(1e-5)
                        }
                        Relational::Near { max_distance, .. } => distance() <= *max_distance,
                    }
                })
            }
        })
    }
}
impl<'a> Context<'a> {
    pub fn local(self, ast: &SelectorAst, transform: Transform3) -> Result<Vec<u32>> {
        let (ids, n, _) = self.run(ast, transform.matrix()?, None)?;
        guard_count(ast, n)?;
        Ok(ids)
    }
    fn run(
        self,
        ast: &SelectorAst,
        placement: DMat4,
        world: Option<(&'a WorldAssembly, &'a PlacedPart)>,
    ) -> Result<(Vec<u32>, usize, Option<EdgeSelectionStats>)> {
        ast.validate()?;
        let m = self.m;
        let (matrix, to_world) = if ast.space == Some(Space::World) {
            (placement, DMat4::IDENTITY)
        } else {
            (DMat4::IDENTITY, placement)
        };
        let points = m
            .vertices
            .iter()
            .map(|&v| matrix.transform_point3(v))
            .collect::<Vec<_>>();
        if let Some(s) = &ast.scope
            && (s.parts.as_ref().is_some_and(|p| !p.contains(self.part))
                || s.tags
                    .as_ref()
                    .is_some_and(|ts| !ts.iter().all(|t| self.tags.contains(t)))
                || s.bounds.is_some_and(|b| {
                    !Aabb3::from_points(
                        &m.vertices
                            .iter()
                            .map(|&v| placement.transform_point3(v))
                            .collect::<Vec<_>>(),
                    )
                    .is_some_and(|a| spatial::overlaps(a, b))
                }))
        {
            return Ok((vec![], 0, None));
        }
        let winding = matrix.determinant().signum();
        let normals = m
            .faces
            .iter()
            .map(|f| area_vector(&points, &f.vertices) * winding)
            .collect();
        let scope = Scope {
            maxima: Default::default(),
            ctx: self,
            to_world,
            winding,
            points,
            normals,
            world,
        };
        let mut ids = vec![];
        let mut seen = BTreeSet::new();
        let mut stats = None;
        let mut visit = |i: usize, c: Candidate<'_>| -> Result<()> {
            if scope.test(&c, &ast.predicate)? {
                if let Some(g) = &ast.guard {
                    for &j in &c.faces {
                        if let Some(r) = m.provenance.get(m.faces[j].provenance) {
                            guard_mapping(g, r)?;
                        }
                    }
                }
                if matches!(ast.domain, Domain::Feature | Domain::FaceGroup)
                    && !seen.insert(c.id.to_owned())
                {
                    return Ok(());
                }
                ids.push(i as u32);
            }
            Ok(())
        };
        let point = |i: u32| scope.points[i as usize];
        match ast.domain {
            Domain::Part | Domain::Instance => visit(
                0,
                Candidate {
                    faces: (0..m.faces.len()).collect(),
                    id: if ast.domain == Domain::Instance {
                        world
                            .and_then(|(_, p)| p.key.scene_instance.as_ref())
                            .map_or(scope.ctx.part.as_str(), |id| id.as_str())
                    } else {
                        scope.ctx.part.as_str()
                    },
                    points: scope.points.clone(),
                    edge: None,
                },
            )?,
            Domain::Face | Domain::FaceGroup | Domain::Feature => {
                for (i, f) in m.faces.iter().enumerate() {
                    let id = match ast.domain {
                        Domain::FaceGroup => {
                            if let Some(g) = &f.face_group {
                                g.as_str()
                            } else {
                                continue;
                            }
                        }
                        Domain::Feature => {
                            if let Some(r) = m.provenance.get(f.provenance) {
                                r.origin.as_str()
                            } else {
                                continue;
                            }
                        }
                        _ => "",
                    };
                    visit(
                        i,
                        Candidate {
                            faces: vec![i],
                            id,
                            points: f.vertices.iter().copied().map(point).collect(),
                            edge: None,
                        },
                    )?;
                }
            }
            Domain::Edge => {
                let adj = m.adjacency()?;
                for (i, (&(a, b), hs)) in adj.incidence.iter().enumerate() {
                    let h = &adj.half_edges[hs[0]];
                    visit(
                        i,
                        Candidate {
                            faces: hs.iter().map(|&h| adj.half_edges[h].face).collect(),
                            id: "",
                            points: vec![point(h.vertex), point(adj.half_edges[h.next].vertex)],
                            edge: Some((a, b)),
                        },
                    )?;
                }
                if world.is_some() {
                    stats = EdgeSelectionStats::measure(&adj, &scope.points, &ids, winding, |i| {
                        scope.normals[i]
                    });
                }
            }
            Domain::Vertex => {
                let mut faces = vec![vec![]; m.vertices.len()];
                for (i, f) in m.faces.iter().enumerate() {
                    for &v in &f.vertices {
                        faces[v as usize].push(i);
                    }
                }
                for (i, faces) in faces.into_iter().enumerate() {
                    visit(
                        i,
                        Candidate {
                            faces,
                            id: "",
                            points: vec![point(i as u32)],
                            edge: None,
                        },
                    )?;
                }
            }
            Domain::Anchor => {
                for (i, (a, p)) in m.anchors.iter().enumerate() {
                    visit(
                        i,
                        Candidate {
                            faces: vec![],
                            id: a.as_str(),
                            points: vec![matrix.transform_point3(p.position)],
                            edge: None,
                        },
                    )?;
                }
            }
        }
        if let Some(grow) = &ast.grow {
            ids = grow_faces(m, &scope.normals, &ids, grow)?;
            if let Some(g) = &ast.guard {
                for &i in &ids {
                    if let Some(r) = m.provenance.get(m.faces[i as usize].provenance) {
                        guard_mapping(g, r)?;
                    }
                }
            }
        }
        let n = ids.len();
        // Guards count semantic groups. Consumers need every polygon in them.
        if ast.domain == Domain::FaceGroup {
            ids = m
                .faces
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    f.face_group
                        .as_ref()
                        .filter(|g| seen.contains(g.as_str()))
                        .map(|_| i as u32)
                })
                .collect();
        }
        Ok((ids, n, stats))
    }
}
/// Multi-source breadth-first traversal. Coincident vertices, corners and
/// non-manifold junctions do not create a path between faces.
fn grow_faces(
    m: &PolyMesh,
    normals: &[DVec3],
    seeds: &[u32],
    grow: &FaceGrowth,
) -> Result<Vec<u32>> {
    use std::collections::VecDeque;
    if seeds.is_empty() || grow.steps == Some(0) {
        return Ok(seeds.to_vec());
    }
    let adj = m.adjacency()?;
    let mut neighbors = vec![Vec::new(); m.faces.len()];
    let cosine = grow.max_angle_deg.map(|deg| deg.to_radians().cos());
    for (edge, incident) in adj.incidence {
        let [a, b] = incident[..] else { continue };
        let (a, b) = (adj.half_edges[a].face, adj.half_edges[b].face);
        if (grow.stop_at_hard_edge && m.hard_edges.contains(&edge))
            || (grow.stop_at_uv_seam && m.uv_seams.contains(&edge))
            || (grow.stop_at_material && m.faces[a].material_slot != m.faces[b].material_slot)
            || cosine.is_some_and(|limit| {
                normals[a]
                    .normalize_or_zero()
                    .dot(normals[b].normalize_or_zero())
                    < limit - 1e-10
            })
        {
            continue;
        }
        neighbors[a].push(b);
        neighbors[b].push(a);
    }
    let mut visited = vec![false; m.faces.len()];
    let mut queue = VecDeque::new();
    for &i in seeds {
        visited[i as usize] = true;
        queue.push_back((i as usize, 0));
    }
    while let Some((i, depth)) = queue.pop_front() {
        if grow.steps == Some(depth) {
            break;
        }
        for &j in &neighbors[i] {
            if !visited[j] {
                visited[j] = true;
                queue.push_back((j, depth + 1));
            }
        }
    }
    Ok(visited
        .into_iter()
        .enumerate()
        .filter_map(|(i, hit)| hit.then_some(i as u32))
        .collect())
}

/// A single placed mesh, with world predicates and a per-placement count guard.
pub fn selected_faces(
    world: &WorldAssembly,
    part: &EvaluatedPart,
    ast: &SelectorAst,
) -> Result<Vec<u32>> {
    if ast.domain != Domain::Face {
        return Err(invalid("scatter_surface requires a face selector"));
    }
    let q = world.placed(part);
    let (ids, count, _) = Context {
        part: &q.key.part_id,
        node: &part.node,
        tags: &q.tags,
        m: &part.evaluated,
    }
    .run(ast, q.matrix(), Some((world, q)))?;
    guard_count(ast, count)?;
    Ok(ids)
}

pub fn select(world: &WorldAssembly, ast: &SelectorAst) -> Result<Vec<Selection>> {
    let mut result = vec![];
    let mut n = 0;
    for (id, p) in &world.parts {
        if ast.domain == Domain::Instance && p.instance.is_none() {
            continue;
        }
        let q = world.placed(p);
        let (indices, count, edge_stats) = Context {
            part: &q.key.part_id,
            node: &p.node,
            tags: &q.tags,
            m: &p.evaluated,
        }
        .run(ast, q.matrix(), Some((world, q)))?;
        if !indices.is_empty() {
            n += count;
            result.push(Selection {
                part: id.clone(),
                domain: ast.domain,
                edge_stats,
                indices,
                snapshot_hash: p.snapshot_hash,
            });
        }
    }
    guard_count(ast, n)?;
    Ok(result)
}
