use super::*;
use SelectorDomain as Domain;
use polykeel_mesh::{EditableMesh, ProvenanceTable, edge_key, loop_edges};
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
    pub(crate) fn measure(
        m: &EditableMesh<'_>,
        ids: &[u32],
        matrix: DMat4,
    ) -> Result<Option<Self>> {
        if ids.is_empty() {
            return Ok(None);
        }
        let winding = matrix.determinant().signum();
        let mut stats = Self {
            convex: 0,
            concave: 0,
            boundary: 0,
            min_length: f64::INFINITY,
            suggested_max_width: f64::INFINITY,
        };
        let point = |i| matrix.transform_point3(m.point(i).unwrap());
        for &id in ids {
            let e = m.edge_at(id).ok_or_else(|| invalid("unknown edge"))?;
            let fan = m.edge_faces(e);
            let (a, b) = oriented(m, e, &fan);
            let edge = point(b) - point(a);
            let len = edge.length();
            stats.min_length = stats.min_length.min(len);
            stats.suggested_max_width = stats.suggested_max_width.min(0.45 * len);
            stats.boundary += usize::from(fan.len() == 1);
            if let [i, j] = fan[..] {
                let normal = |f| area_vector(m, matrix, f);
                let turn = winding * dihedral(normal(i), normal(j), edge);
                stats.convex += usize::from(turn > 1e-9);
                stats.concave += usize::from(turn < -1e-9);
            }
            for f in fan {
                let ids = m.face_vertices(f).unwrap();
                let i = loop_edges(ids).position(|x| x == e).unwrap();
                let d = point(ids[(i + 2) % ids.len()]) - point(ids[(i + 1) % ids.len()]);
                let clearance = d.cross(edge).length() / len;
                if clearance > 1e-9 {
                    stats.suggested_max_width = stats.suggested_max_width.min(clearance * 0.45);
                }
            }
        }
        Ok(Some(stats))
    }
}
fn oriented(m: &EditableMesh<'_>, e: Edge, fan: &[u32]) -> Edge {
    let Some(&first) = fan.first() else {
        return e;
    };
    let ids = m.face_vertices(first).unwrap();
    let i = loop_edges(ids).position(|x| x == e).unwrap();
    (ids[i], ids[(i + 1) % ids.len()])
}
fn area_vector(m: &EditableMesh<'_>, matrix: DMat4, f: u32) -> DVec3 {
    let ids = m.face_vertices(f).unwrap();
    let point = |i| matrix.transform_point3(m.point(i).unwrap());
    polykeel_mesh::area_vector(ids, point)
}
fn dihedral(a: DVec3, b: DVec3, edge: DVec3) -> f64 {
    a.normalize_or_zero()
        .cross(b.normalize_or_zero())
        .dot(edge.normalize_or_zero())
}
pub(crate) fn indexed_vertices(
    m: &EditableMesh<'_>,
    d: Domain,
    ids: &[u32],
) -> Result<BTreeSet<u32>> {
    let mut vs = BTreeSet::new();
    match d {
        Domain::Vertex => vs.extend(ids),
        Domain::Edge => {
            for &i in ids {
                let (a, b) = m.edge_at(i).ok_or_else(|| invalid("unknown edge"))?;
                vs.extend([a, b]);
            }
        }
        Domain::Face | Domain::Feature | Domain::FaceGroup => {
            for &f in ids {
                vs.extend(m.face_vertices(f).ok_or_else(|| invalid("unknown face"))?);
            }
        }
        Domain::Part | Domain::Instance => vs.extend(m.vertex_ids()),
        _ => return Err(invalid("target requires mesh elements")),
    }
    Ok(vs)
}

pub fn vertices(m: &PolyMesh, domain: Domain, ids: &[u32]) -> Result<BTreeSet<u32>> {
    let mut vs = BTreeSet::new();
    match domain {
        Domain::Edge => {
            return indexed_vertices(&EditableMesh::from_polygons(m)?, domain, ids);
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
        Domain::Edge => EditableMesh::from_polygons(m)?.edge_count(),
        Domain::Face | Domain::Feature | Domain::FaceGroup => m.faces.len(),
        Domain::Anchor => m.anchors.len(),
        _ => 1,
    })
}
pub fn snapshot(m: &k::Generated, e: &SnapshotElement) -> Result<(Domain, Vec<u32>)> {
    indexed_snapshot(&EditableMesh::from_polygons(m)?, &m.provenance, e)
}
pub fn indexed_snapshot(
    m: &EditableMesh<'_>,
    provenance: &ProvenanceTable,
    e: &SnapshotElement,
) -> Result<(Domain, Vec<u32>)> {
    let (d, i, valid) = match e {
        SnapshotElement::Vertex(i) => (Domain::Vertex, *i, m.point(*i).is_some()),
        SnapshotElement::Face(i) => (Domain::Face, *i, m.face_vertices(*i).is_some()),
        SnapshotElement::Edge(i) => (Domain::Edge, *i, m.edge_at(*i).is_some()),
        _ => {
            let ids: Vec<_> = m
                .face_ids()
                .filter(|&i| {
                    provenance
                        .get(m.face_info(i).unwrap().provenance)
                        .is_some_and(|r| match e {
                            SnapshotElement::Tag(t) => r.tags.contains(t),
                            SnapshotElement::Feature(fid) => r.origin == *fid,
                            _ => false,
                        })
                })
                .collect();
            if ids.is_empty() {
                return Err(invalid("snapshot feature not found"));
            }
            return Ok((Domain::Face, ids));
        }
    };
    if !valid {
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
pub(crate) fn guard_count(ast: &SelectorAst, n: usize) -> Result<()> {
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
            SelectorExpr::Geometric(Geometric::Bounds {
                space: Some(Space::Local),
                ..
            }) => false,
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
pub(crate) struct MeshContext<'a> {
    pub part: &'a PartId,
    pub node: &'a NodeId,
    pub tags: &'a [String],
    pub m: &'a EditableMesh<'a>,
    pub provenance: &'a ProvenanceTable,
}
struct Candidate<'a> {
    index: u32,
    seed: Option<u32>,
    faces: &'a [u32],
    edge: Option<Edge>,
    id: &'a str,
    points: &'a [DVec3],
}
struct Scope<'a> {
    maxima: std::cell::RefCell<BTreeMap<[u64; 3], f64>>,
    ctx: MeshContext<'a>,
    to_local: DMat4,
    matrix: DMat4,
    to_world: DMat4,
    winding: f64,

    world: Option<(&'a WorldAssembly, &'a PlacedPart)>,
}
impl Candidate<'_> {
    fn center(&self) -> DVec3 {
        self.points.iter().sum::<DVec3>() / self.points.len() as f64
    }
}
impl Scope<'_> {
    fn normal(&self, f: u32) -> DVec3 {
        area_vector(self.ctx.m, self.matrix, f) * self.winding
    }
    fn point(&self, v: u32) -> DVec3 {
        self.matrix.transform_point3(self.ctx.m.point(v).unwrap())
    }

    fn test(&self, c: &Candidate<'_>, pred: &SelectorExpr) -> Result<bool> {
        let m = self.ctx.m;
        let face = |i| m.face_info(i).unwrap();
        let bounds = || Aabb3::from_points(c.points).ok_or_else(|| invalid("empty selection"));
        let world_bounds = || {
            c.points
                .iter()
                .map(|&p| {
                    let p = self.to_world.transform_point3(p);
                    Aabb3 { min: p, max: p }
                })
                .reduce(Aabb3::union)
                .ok_or_else(|| invalid("empty selection"))
        };
        let turn = || match c.faces[..] {
            [a, b] if c.edge.is_some() => {
                self.winding * dihedral(self.normal(a), self.normal(b), c.points[1] - c.points[0])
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
                        let r = self.ctx.provenance.get(f.provenance);
                        s.id.as_ref().is_none_or(|x| {
                            x == c.id
                                || x == self.ctx.part.as_str()
                                || r.is_some_and(|r| r.origin.as_str() == x)
                                || f.group.is_some_and(|g| g.as_str() == x)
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
                            && s.material.as_ref().is_none_or(|x| *x == *f.material)
                            && s.face_group.as_ref().is_none_or(|x| Some(x) == f.group)
                    })
            }
            SelectorExpr::Geometric(g) => match g {
                Geometric::All {} => true,
                Geometric::Island { vertex, edge, face } => {
                    let seed = island_seed(m, *vertex, *edge, *face)?;
                    let v = c
                        .seed
                        .ok_or_else(|| invalid("island requires a mesh element"))?;
                    m.island(v)? == m.island(seed)?
                }
                Geometric::Indices { indices } => indices.binary_search(&c.index).is_ok(),
                Geometric::Endpoints { vertices: [a, b] } => c.edge == Some(edge_key(*a, *b)),
                Geometric::NearPoint { point, radius } => {
                    c.center().distance_squared(*point) <= radius * radius
                }
                Geometric::Sides { count } => c.edge.is_none() && c.points.len() == *count as usize,
                Geometric::Loose {} => {
                    c.faces.is_empty()
                        && (c.edge.is_some()
                            || c.seed
                                .is_some_and(|v| m.loose_edges().neighbors(v).is_empty()))
                }
                Geometric::NormalWithin { normal, angle_deg } => c.faces.iter().any(|&i| {
                    self.normal(i).normalize_or_zero().dot(normal.normalize())
                        >= angle_deg.to_radians().cos() - 1e-10
                }),
                Geometric::Top { axis, tolerance } => {
                    let axis = axis.unwrap_or(DVec3::Y).normalize();
                    let top = *self
                        .maxima
                        .borrow_mut()
                        .entry(axis.to_array().map(f64::to_bits))
                        .or_insert_with(|| {
                            m.vertex_ids()
                                .map(|v| self.point(v).dot(axis))
                                .fold(f64::NEG_INFINITY, f64::max)
                        });
                    (c.faces.len() != 1
                        || c.edge.is_some()
                        || c.points.len() < 3
                        || self.normal(c.faces[0]).dot(axis) > 0.)
                        && c.points
                            .iter()
                            .all(|p| p.dot(axis) >= top - tolerance.unwrap_or(1e-6))
                }
                Geometric::Sharp { min_angle_deg } => {
                    c.edge.is_some()
                        && c.faces.len() == 2
                        && self
                            .normal(c.faces[0])
                            .angle_between(self.normal(c.faces[1]))
                            .to_degrees()
                            + 1e-10
                            >= min_angle_deg.unwrap_or(30.)
                }
                Geometric::Boundary {} => c.edge.is_some() && c.faces.len() == 1,
                Geometric::Convex {} => turn() > 1e-9,
                Geometric::Concave {} => turn() < -1e-9,
                Geometric::CutBoundary { tag } => {
                    let cut = |i| {
                        self.ctx
                            .provenance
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
                    c.faces.iter().map(|&i| self.normal(i).length() * 0.5).sum(),
                    *min,
                    *max,
                ),
                Geometric::Length { min, max } => range(bounds()?.diagonal(), *min, *max),
                Geometric::Bounds {
                    bounds: b,
                    mode,
                    space,
                } => {
                    let transform = if *space == Some(Space::Local) {
                        self.to_local
                    } else {
                        self.to_world
                    };
                    if *mode == Some(BoundsMode::Center) {
                        let p = transform.transform_point3(c.center());
                        inside(Aabb3 { min: p, max: p }, *b)
                    } else {
                        let a = c
                            .points
                            .iter()
                            .map(|&p| {
                                let p = transform.transform_point3(p);
                                Aabb3 { min: p, max: p }
                            })
                            .reduce(Aabb3::union)
                            .ok_or_else(|| invalid("empty selection"))?;
                        if *mode == Some(BoundsMode::Intersects) {
                            spatial::overlaps(a, *b)
                        } else {
                            inside(a, *b)
                        }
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
                                    .transform_vector3(self.normal(i))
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
                    .and_then(|e| m.flags(e).crease)
                    .is_some_and(|w| range(w, *min, *max)),
                Geometric::HardEdge {} => c.edge.is_some_and(|e| m.flags(e).hard),
                Geometric::UvSeam {} => c.edge.is_some_and(|e| m.flags(e).seam),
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

fn island_seed(
    m: &EditableMesh<'_>,
    vertex: Option<u32>,
    edge: Option<u32>,
    face: Option<u32>,
) -> Result<u32> {
    vertex
        .filter(|&i| m.point(i).is_some())
        .or_else(|| edge.and_then(|i| m.edge_at(i)).map(|e| e.0))
        .or_else(|| face.and_then(|i| m.face_vertices(i)).map(|v| v[0]))
        .ok_or_else(|| invalid("unknown island seed"))
}

/// To restrict an AND it suffices to have candidates from one child. An OR
/// needs an index for every child. Never prune a negation. Run the original
/// predicate on every survivor, even for an explicit ID.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Search {
    Spatial,
    Properties,
    Wide,
}

struct Planner<'a, 'm> {
    scope: &'a Scope<'m>,
    ast: &'a SelectorAst,
    placement: DMat4,
    wide: bool,
}

impl Planner<'_, '_> {
    fn plan(&mut self, expr: &SelectorExpr) -> Result<Option<Vec<u32>>> {
        // Seed errors must survive empty intersections and short circuits.
        validate_seeds(self.scope.ctx.m, expr)?;
        let mut ids = self
            .candidates(expr, Search::Spatial)
            .or_else(|| self.candidates(expr, Search::Properties));
        if ids.is_none() && self.wide && self.ast.nearest.is_none() {
            // A broad box alone still needs all its hits. For nearest(), the
            // distance-ordered traversal can instead stop at the first bound.
            ids = self.candidates(expr, Search::Wide);
        }
        Ok(ids)
    }

    fn spatial(
        &mut self,
        bounds: Aabb3,
        local: bool,
        intersects: bool,
        pass: Search,
    ) -> Option<Vec<u32>> {
        if !local && intersects && self.placement != DMat4::IDENTITY {
            return None;
        }
        let b = if local || self.placement == DMat4::IDENTITY {
            bounds
        } else {
            spatial::transform_bounds(bounds, self.placement.inverse())
        };
        // A centroid or a transformed point can round past an exact endpoint.
        // Only expand the candidate query. The original predicate decides.
        let b = spatial::expanded(b, 1e-10 * (1. + b.min.abs().max(b.max.abs()).max_element()));
        let m = self.scope.ctx.m;
        let limit = if pass == Search::Wide {
            usize::MAX
        } else {
            16_384
        };
        let hits = match self.ast.domain {
            Domain::Vertex => m.candidates(b, true, limit),
            Domain::Face | Domain::Feature | Domain::FaceGroup => m.candidates(b, false, limit),
            Domain::Edge => m.edge_candidates(b, limit),
            _ => return None,
        };
        self.wide |= hits.is_none();
        hits
    }

    fn candidates(&mut self, expr: &SelectorExpr, pass: Search) -> Option<Vec<u32>> {
        let m = self.scope.ctx.m;
        let domain = self.ast.domain;
        match expr {
            SelectorExpr::And(items) => {
                let mut best: Option<Vec<u32>> = None;
                for item in items {
                    if let Some(ids) = self.candidates(item, pass)
                        && best.as_ref().is_none_or(|old| ids.len() < old.len())
                    {
                        if ids.is_empty() || (pass != Search::Spatial && ids.len() <= 128) {
                            return Some(ids);
                        }
                        best = Some(ids);
                    }
                }
                best
            }
            SelectorExpr::Or(items) => {
                let mut hits = Vec::new();
                for item in items {
                    hits.append(&mut self.candidates(item, pass)?);
                }
                hits.sort_unstable();
                hits.dedup();
                Some(hits)
            }
            SelectorExpr::Not(_) => None,
            SelectorExpr::Geometric(Geometric::Indices { indices }) => {
                let mut ids = indices.clone();
                ids.retain(|&i| match domain {
                    Domain::Vertex => m.point(i).is_some(),
                    Domain::Edge => m.edge_at(i).is_some(),
                    Domain::Face | Domain::Feature | Domain::FaceGroup => {
                        m.face_vertices(i).is_some()
                    }
                    _ => false,
                });
                Some(ids)
            }
            SelectorExpr::Geometric(Geometric::Endpoints { vertices: [a, b] }) => {
                Some(m.edge_id((*a, *b)).into_iter().collect())
            }
            SelectorExpr::Geometric(Geometric::Bounds {
                bounds,
                mode,
                space,
            }) => self.spatial(
                *bounds,
                *space == Some(Space::Local),
                *mode == Some(BoundsMode::Intersects),
                pass,
            ),
            SelectorExpr::Geometric(Geometric::NearPoint { point, radius }) => {
                let d = DVec3::splat(*radius);
                self.spatial(
                    Aabb3 {
                        min: *point - d,
                        max: *point + d,
                    },
                    self.ast.space != Some(Space::World),
                    false,
                    pass,
                )
            }
            SelectorExpr::Geometric(Geometric::Loose {}) if domain == Domain::Edge => Some(
                m.loose_edges()
                    .iter()
                    .filter_map(|e| m.edge_id(e))
                    .collect(),
            ),
            _ if pass != Search::Spatial => property_plan(self.scope, domain, expr),
            _ => None,
        }
    }
}
fn validate_seeds(m: &EditableMesh<'_>, expr: &SelectorExpr) -> Result<()> {
    match expr {
        SelectorExpr::Geometric(Geometric::Island { vertex, edge, face }) => {
            island_seed(m, *vertex, *edge, *face)?;
        }
        SelectorExpr::And(items) | SelectorExpr::Or(items) => {
            for item in items {
                validate_seeds(m, item)?;
            }
        }
        SelectorExpr::Not(inner) => validate_seeds(m, inner)?,
        _ => {}
    }
    Ok(())
}

// Prefer exact IDs and spatial bounds. Consult property ranges only when
// those are unavailable, otherwise a tiny box could force a full scan.
fn property_plan(scope: &Scope<'_>, domain: Domain, expr: &SelectorExpr) -> Option<Vec<u32>> {
    use Geometric as G;
    let m = scope.ctx.m;
    let local = scope.matrix == DMat4::IDENTITY;
    if matches!(expr, SelectorExpr::Semantic(_)) && domain == Domain::Face && m.plain_triangles() {
        if let Some(i) = m.plain_face_sample()
            && scope
                .test(
                    &Candidate {
                        index: i,
                        seed: None,
                        faces: &[i],
                        id: "",
                        points: &[],
                        edge: None,
                    },
                    expr,
                )
                .ok()?
        {
            return None;
        }
        return Some(m.modified_faces().collect());
    }
    let SelectorExpr::Geometric(g) = expr else {
        return None;
    };
    match (domain, g) {
        (_, G::Island { vertex, edge, face }) => {
            let seed = island_seed(m, *vertex, *edge, *face).ok()?;
            let vs = m
                .indexed_island(seed, 65_536)
                .or_else(|| m.small_island(seed, 128))?;
            if domain == Domain::Vertex {
                return Some(vs);
            }
            let fs: BTreeSet<_> = vs
                .iter()
                .flat_map(|&v| m.incident_faces(v).iter().copied())
                .collect();
            if domain == Domain::Face {
                return Some(fs.into_iter().collect());
            }
            let mut es = BTreeSet::new();
            for f in fs {
                es.extend(loop_edges(m.face_vertices(f)?));
            }
            for v in vs {
                es.extend(m.loose_edges().neighbors(v).iter().map(|&b| edge_key(v, b)));
            }
            Some(es.into_iter().filter_map(|e| m.edge_id(e)).collect())
        }
        (Domain::Vertex, G::Loose {}) => Some(m.loose_vertices()),
        (Domain::Edge, G::Length { min, max }) if local => m.length_candidates(*min, *max),
        (Domain::Edge, G::Sharp { min_angle_deg }) if local => {
            m.sharp_candidates(min_angle_deg.unwrap_or(30.0))
        }
        (Domain::Edge, G::Boundary {}) => Some(m.boundary_candidates()),
        (Domain::Edge, G::Crease { .. } | G::UvSeam {} | G::HardEdge {}) => Some(m.marked_edges()),
        (Domain::Face, G::Sides { count }) => {
            m.property_candidates(|r| (r.sides[0]..=r.sides[1]).contains(&(*count as usize)))
        }
        (Domain::Face, G::Area { min, max }) if local => m.property_candidates(|r| {
            min.is_none_or(|lo| lo <= r.area[1]) && max.is_none_or(|hi| hi >= r.area[0])
        }),
        (Domain::Face, G::NormalWithin { normal, angle_deg }) if local => {
            let n = normal.normalize();
            let limit = angle_deg.to_radians().cos() - 1.1e-10;
            m.property_candidates(|r| {
                (r.normals.min * n).max(r.normals.max * n).element_sum() >= limit
            })
        }
        _ => None,
    }
}

impl Context<'_> {
    pub fn local(self, ast: &SelectorAst, transform: Transform3) -> Result<Vec<u32>> {
        let mesh = EditableMesh::from_polygons(self.m)?;
        MeshContext {
            part: self.part,
            node: self.node,
            tags: self.tags,
            m: &mesh,
            provenance: &self.m.provenance,
        }
        .local(ast, transform)
    }
}

impl<'a> MeshContext<'a> {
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
        if let Some(s) = &ast.scope
            && (s.parts.as_ref().is_some_and(|p| !p.contains(self.part))
                || s.tags
                    .as_ref()
                    .is_some_and(|ts| !ts.iter().all(|t| self.tags.contains(t)))
                || s.bounds.is_some_and(|b| {
                    if world.is_none() && placement == DMat4::IDENTITY {
                        return !m.vertex_bounds_overlap(b);
                    }
                    !world
                        .map(|(_, p)| p.world_aabb)
                        .or_else(|| {
                            m.vertex_ids()
                                .map(|i| {
                                    let p = placement.transform_point3(m.point(i).unwrap());
                                    Aabb3 { min: p, max: p }
                                })
                                .reduce(Aabb3::union)
                        })
                        .is_some_and(|a| spatial::overlaps(a, b))
                }))
        {
            return Ok((vec![], 0, None));
        }
        let scope = Scope {
            maxima: Default::default(),
            ctx: self,
            to_world,
            matrix,
            winding: matrix.determinant().signum(),
            to_local: matrix.inverse(),
            world,
        };
        // Borrow the common case. Only unordered explicit index predicates
        // need a private copy for binary search.
        fn needs_sort(expr: &SelectorExpr) -> bool {
            match expr {
                SelectorExpr::Geometric(Geometric::Indices { indices }) => !indices.is_sorted(),
                SelectorExpr::And(items) | SelectorExpr::Or(items) => items.iter().any(needs_sort),
                SelectorExpr::Not(inner) => needs_sort(inner),
                _ => false,
            }
        }
        fn normalize(expr: &mut SelectorExpr) {
            match expr {
                SelectorExpr::Geometric(Geometric::Indices { indices }) => indices.sort_unstable(),
                SelectorExpr::And(items) | SelectorExpr::Or(items) => {
                    items.iter_mut().for_each(normalize)
                }
                SelectorExpr::Not(inner) => normalize(inner),
                _ => {}
            }
        }
        let mut predicate = std::borrow::Cow::Borrowed(&ast.predicate);
        if needs_sort(&predicate) {
            normalize(predicate.to_mut());
        }
        let plan = Planner {
            scope: &scope,
            ast,
            placement,
            wide: false,
        }
        .plan(&predicate)?;
        let mut ids = vec![];
        let mut seen = BTreeSet::new();
        let mut distance = f64::INFINITY;
        let mut nearest_faces = vec![];
        let guard = ast.guard.as_ref().filter(|g| {
            g.allow_split.is_some() || g.allow_merged.is_some() || g.min_mapping.is_some()
        });
        let check_mapping = |faces: &[u32]| -> Result<()> {
            if let Some(g) = guard {
                for &j in faces {
                    if let Some(r) = scope.ctx.provenance.get(m.face_info(j).unwrap().provenance) {
                        guard_mapping(g, r)?;
                    }
                }
            }
            Ok(())
        };
        let mut visit = |c: Candidate<'_>| -> Result<f64> {
            if !scope.test(&c, &predicate)? {
                return Ok(distance);
            }
            if let Some(point) = ast.nearest {
                let d = c.center().distance_squared(point);
                if d > distance || (d == distance && ids.first().is_some_and(|&id| id <= c.index)) {
                    return Ok(distance);
                }
                distance = d;
                ids.clear();
                if guard.is_some() {
                    nearest_faces.clear();
                    nearest_faces.extend_from_slice(c.faces);
                }
            } else {
                check_mapping(c.faces)?;
            }
            if matches!(ast.domain, Domain::Feature | Domain::FaceGroup)
                && !seen.insert(c.id.to_owned())
            {
                return Ok(distance);
            }
            ids.push(c.index);
            Ok(distance)
        };
        let point = |i| scope.point(i);
        match ast.domain {
            Domain::Part | Domain::Instance => {
                visit(Candidate {
                    index: 0,
                    seed: None,
                    faces: &m.face_ids().collect::<Vec<_>>(),
                    id: if ast.domain == Domain::Instance {
                        world
                            .and_then(|(_, p)| p.key.scene_instance.as_ref())
                            .map_or(scope.ctx.part.as_str(), |id| id.as_str())
                    } else {
                        scope.ctx.part.as_str()
                    },
                    points: &m.vertex_ids().map(point).collect::<Vec<_>>(),
                    edge: None,
                })?;
            }
            Domain::Anchor => {
                for (i, (a, p)) in m.anchors().enumerate() {
                    visit(Candidate {
                        index: i as u32,
                        seed: None,
                        faces: &[],
                        id: a.as_str(),
                        points: &[matrix.transform_point3(p.position)],
                        edge: None,
                    })?;
                }
            }
            domain => {
                let mut points = Vec::with_capacity(4);
                let mut evaluate = |i| -> Result<f64> {
                    match domain {
                        Domain::Edge => {
                            let e = m.edge_at(i).ok_or_else(|| invalid("unknown edge"))?;
                            let faces = m.edge_faces(e);
                            let (a, b) = oriented(m, e, &faces);
                            visit(Candidate {
                                index: i,
                                seed: Some(a),
                                faces: &faces,
                                id: "",
                                points: &[point(a), point(b)],
                                edge: Some(e),
                            })
                        }
                        Domain::Vertex => visit(Candidate {
                            index: i,
                            seed: Some(i),
                            faces: m.incident_faces(i),
                            id: "",
                            points: &[point(i)],
                            edge: None,
                        }),
                        _ => {
                            let id = match domain {
                                Domain::FaceGroup => {
                                    if let Some(g) = m.face_info(i).unwrap().group {
                                        g.as_str()
                                    } else {
                                        return Ok(f64::INFINITY);
                                    }
                                }
                                Domain::Feature => {
                                    if let Some(r) =
                                        scope.ctx.provenance.get(m.face_info(i).unwrap().provenance)
                                    {
                                        r.origin.as_str()
                                    } else {
                                        return Ok(f64::INFINITY);
                                    }
                                }
                                _ => "",
                            };
                            let fv = m.face_vertices(i).unwrap();
                            points.clear();
                            points.extend(fv.iter().copied().map(point));
                            visit(Candidate {
                                index: i,
                                seed: Some(fv[0]),
                                faces: &[i],
                                id,
                                points: &points,
                                edge: None,
                            })
                        }
                    }
                };
                if let Some(list) = plan {
                    for i in list {
                        evaluate(i)?;
                    }
                } else if let Some(p) = ast.nearest {
                    let lower = |b: Aabb3| {
                        let b = if matrix == DMat4::IDENTITY {
                            b
                        } else {
                            spatial::transform_bounds(b, matrix)
                        };
                        let margin = 1e-12 * (1. + b.min.abs().max(b.max.abs()).max_element());
                        ((b.min - p).max(p - b.max) - DVec3::splat(margin))
                            .max(DVec3::ZERO)
                            .length_squared()
                    };
                    if domain == Domain::Edge {
                        let mut best = f64::INFINITY;
                        for e in m.loose_edges().iter() {
                            best = best.min(evaluate(m.edge_id(e).unwrap())?);
                        }
                        m.visit_nearest(false, lower, |f| {
                            for e in loop_edges(m.face_vertices(f).unwrap()) {
                                best = best.min(evaluate(m.edge_id(e).unwrap())?);
                            }
                            Ok(best)
                        })?;
                    } else {
                        m.visit_nearest(domain == Domain::Vertex, lower, evaluate)?;
                    }
                } else {
                    match domain {
                        Domain::Edge => {
                            for i in 0..m.edge_count() as u32 {
                                evaluate(i)?;
                            }
                        }
                        Domain::Vertex => {
                            for i in m.vertex_ids() {
                                evaluate(i)?;
                            }
                        }
                        _ => {
                            for i in m.face_ids() {
                                evaluate(i)?;
                            }
                        }
                    }
                }
            }
        }
        check_mapping(&nearest_faces)?;
        if let Some(grow) = &ast.grow {
            ids = grow_faces(&scope, &ids, grow)?;
            check_mapping(&ids)?;
        }
        let n = ids.len();
        if ast.domain == Domain::FaceGroup {
            ids = m
                .face_ids()
                .filter(|&i| {
                    m.face_info(i)
                        .unwrap()
                        .group
                        .is_some_and(|g| seen.contains(g.as_str()))
                })
                .collect();
        }
        let stats = if world.is_some() && ast.domain == Domain::Edge {
            EdgeSelectionStats::measure(m, &ids, matrix)?
        } else {
            None
        };
        Ok((ids, n, stats))
    }
}
/// Multi-source breadth-first traversal. Coincident vertices, corners and
/// non-manifold junctions do not create a path between faces.
fn grow_faces(scope: &Scope<'_>, seeds: &[u32], grow: &FaceGrowth) -> Result<Vec<u32>> {
    use std::collections::VecDeque;
    if seeds.is_empty() || grow.steps == Some(0) {
        return Ok(seeds.to_vec());
    }
    let m = scope.ctx.m;
    let cosine = grow.max_angle_deg.map(|deg| deg.to_radians().cos());
    let mut visited: BTreeSet<u32> = seeds.iter().copied().collect();
    let mut queue: VecDeque<_> = seeds.iter().map(|&i| (i, 0u32)).collect();
    while let Some((i, depth)) = queue.pop_front() {
        if grow.steps == Some(depth) {
            break;
        }
        for edge in loop_edges(
            m.face_vertices(i)
                .ok_or_else(|| invalid("unknown growth seed"))?,
        ) {
            let fan = m.edge_faces(edge);
            let [a, b] = fan[..] else { continue };
            let j = if a == i { b } else { a };
            if visited.contains(&j) {
                continue;
            }
            let marks = m.flags(edge);
            if (grow.stop_at_hard_edge && marks.hard)
                || (grow.stop_at_uv_seam && marks.seam)
                || (grow.stop_at_material
                    && m.face_info(i).unwrap().material != m.face_info(j).unwrap().material)
                || cosine.is_some_and(|limit| {
                    scope
                        .normal(i)
                        .normalize_or_zero()
                        .dot(scope.normal(j).normalize_or_zero())
                        < limit - 1e-10
                })
            {
                continue;
            }
            visited.insert(j);
            queue.push_back((j, depth + 1));
        }
    }
    Ok(visited.into_iter().collect())
}

fn placed_selection(
    world: &WorldAssembly,
    part: &EvaluatedPart,
    ast: &SelectorAst,
) -> Result<(Vec<u32>, usize, Option<EdgeSelectionStats>)> {
    let q = world.placed(part);
    MeshContext {
        part: &q.key.part_id,
        node: &part.node,
        tags: &q.tags,
        m: &part.selection_mesh,
        provenance: &part.evaluated.provenance,
    }
    .run(ast, q.matrix(), Some((world, q)))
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
    let (ids, count, _) = placed_selection(world, part, ast)?;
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
        let (indices, count, edge_stats) = placed_selection(world, p, ast)?;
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
