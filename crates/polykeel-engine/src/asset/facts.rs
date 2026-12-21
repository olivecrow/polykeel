use super::*;
use polykeel_lint::{check_topology_with, planar_redundancy};
use polykeel_mesh::{ManifoldDefect, ProvenanceTable};
use std::collections::HashSet;

#[derive(Default, Serialize)]
pub(super) struct Cost {
    pub triangles: usize,
    pub positions: usize,
    pub split_vertices: usize,
    pub topology_positions: usize,
    pub split_overhead: usize,
    pub area_m2: f64,
}

#[derive(Serialize)]
pub(super) struct Group {
    pub part: String,
    pub group: Option<String>,
    pub material: Option<String>,
    pub material_index: Option<usize>,
    #[serde(flatten)]
    pub cost: Cost,
}

#[derive(Serialize)]
pub(super) struct Component {
    pub id: usize,
    pub part: String,
    pub groups: BTreeSet<String>,
    pub first_face: usize,
    pub triangles: usize,
    pub closed: bool,
    pub volume_m3: f64,
    pub bounds: Aabb3,
}

#[derive(Clone, Default)]
pub(super) struct Issue {
    pub count: usize,
    pub examples: Vec<(Vec<usize>, DVec3)>,
}

impl Issue {
    pub fn record(&mut self, count: usize, ids: &[usize], point: DVec3) {
        self.count += count;
        if self.examples.len() < 3 {
            self.examples.push((ids.to_vec(), point));
        }
    }
}

pub(super) type Issues = BTreeMap<&'static str, Issue>;

pub(super) struct Facts {
    pub blas: Arc<MeshBlas>,
    pub labels: Vec<usize>,
    pub components: Vec<Component>,
    pub parts: BTreeMap<String, Cost>,
    pub groups: Vec<Group>,
    pub cost: Value,
    pub issues: Issues,
    pub missing_uv: Issue,
    pub missing_normal: Issue,
    pub gap: Option<f64>,
    pub contacts: Vec<lint::Hit>,
    pub interior: Vec<lint::Hit>,
    pub hidden: Option<Vec<usize>>,
    pub visibility: Option<visibility::Measurement>,
}

struct Labels {
    parts: Vec<String>,
    groups: Vec<Group>,
    runs: Vec<(usize, usize)>,
}

impl Labels {
    fn new(asset: &Asset) -> Self {
        let mut ids = BTreeMap::new();
        let mut groups = vec![];
        let mut parts = vec![];
        let mut part_ids = BTreeMap::new();
        let mut runs = vec![];
        for s in &asset.source.layout.surfaces {
            let p = *part_ids.entry(&s.part).or_insert_with(|| {
                parts.push(s.part.clone());
                parts.len() - 1
            });
            let g = *ids
                .entry((p, &s.group, &s.material, s.material_index))
                .or_insert_with(|| {
                    groups.push(Group {
                        part: s.part.clone(),
                        group: s.group.clone(),
                        material: s.material.clone(),
                        material_index: s.material_index,
                        cost: Cost::default(),
                    });
                    groups.len() - 1
                });
            runs.push((p, g));
        }
        Self {
            parts,
            groups,
            runs,
        }
    }
}

/// Derive a seam-independent mesh without welding or reordering any input.
/// Separate OBJ objects keep independent topology. Group and material cuts
/// constrain planar simplification but never split connected components.
fn topology(asset: &Asset, labels: &Labels) -> Result<TriMesh> {
    let source = asset.mesh();
    let mut mesh = TriMesh {
        corner_normals: source.corner_normals.clone(),
        corner_uvs: source.corner_uvs.clone(),
        corner_colors: source.corner_colors.clone(),
        ..Default::default()
    };
    let names = (0..labels.groups.len())
        .map(|i| FaceGroupId::new(format!("surface_{i}")))
        .collect::<Result<Vec<_>>>()?;
    let mut joined = HashMap::new();
    let join = asset.source.layout.join_seams;
    let direct = labels.parts.len() == 1 && !join;
    if direct {
        mesh.positions.clone_from(&source.positions);
    }
    for (i, &indices) in source.indices.iter().enumerate() {
        let (part, group) = labels.runs[asset.runs[i]];
        mesh.face_groups.push(Some(names[group].clone()));
        let order = asset.order(i);
        if order[1] == 2 {
            let j = 3 * i + 1;
            if !mesh.corner_normals.is_empty() {
                mesh.corner_normals.swap(j, j + 1);
            }
            if !mesh.corner_colors.is_empty() {
                mesh.corner_colors.swap(j, j + 1);
            }
            for uv in mesh.corner_uvs.values_mut() {
                uv.swap(j, j + 1);
            }
        }
        mesh.indices.push(order.map(|j| {
            let v = indices[j];
            if direct {
                return v;
            }
            let p = source.positions[v as usize];
            let key = if join {
                io::point_key(p)
            } else {
                [v as u64, 0, 0]
            };
            *joined.entry((part, key)).or_insert_with(|| {
                mesh.positions.push(p);
                (mesh.positions.len() - 1) as u32
            })
        }));
    }
    Ok(mesh)
}

fn geometric_issues(
    mesh: &TriMesh,
    blas: &MeshBlas,
    components: &mut [Component],
    labels: &[usize],
    defects: &[(usize, ManifoldDefect)],
    issues: &mut Issues,
) {
    let point = |i: u32| mesh.positions[i as usize];
    let mid = |(a, b)| (point(a) + point(b)) * 0.5;
    let mut pinched = HashSet::new();
    for &(face, defect) in defects {
        components[labels[face]].closed = false;
        let (code, pos) = match defect {
            ManifoldDefect::Boundary(e) => ("OPEN_BOUNDARY", mid(e)),
            ManifoldDefect::NonManifoldEdge(e) => ("NON_MANIFOLD", mid(e)),
            ManifoldDefect::Winding(e) => ("INCONSISTENT_WINDING", mid(e)),
            ManifoldDefect::PinchedVertex(v) => {
                pinched.insert(v);
                ("NON_MANIFOLD_VERTEX", point(v))
            }
            ManifoldDefect::Degenerate => ("DEGENERATE_FACE", lint::center(blas.triangle(face))),
        };
        issues.entry(code).or_default().record(1, &[face], pos);
    }
    if !pinched.is_empty() {
        for (i, t) in mesh.indices.iter().enumerate() {
            if t.iter().any(|v| pinched.contains(v)) {
                components[labels[i]].closed = false;
            }
        }
    }
    for c in components {
        if c.closed && c.volume_m3 <= 0. {
            let code = if c.volume_m3 < 0. {
                "INVERTED_SHELL"
            } else {
                "ZERO_VOLUME"
            };
            issues.entry(code).or_default().record(
                1,
                &[c.first_face],
                lint::center(blas.triangle(c.first_face)),
            );
        }
    }
}

fn components(asset: &Asset, blas: &MeshBlas, labels: &[usize]) -> Vec<Component> {
    let mut out = vec![];
    for (face, &id) in labels.iter().enumerate() {
        let surface = asset.surface(face);
        let tri = blas.triangle(face);
        let bounds = Aabb3::from_points(&tri).unwrap();
        if id == out.len() {
            out.push(Component {
                id,
                part: surface.part.clone(),
                groups: BTreeSet::new(),
                first_face: face,
                triangles: 0,
                closed: true,
                volume_m3: 0.,
                bounds,
            });
        }
        let c = &mut out[id];
        if let Some(g) = &surface.group
            && !c.groups.contains(g)
        {
            c.groups.insert(g.clone());
        }
        let origin = blas.triangle(c.first_face)[0];
        let [a, b, d] = tri.map(|p| p - origin);
        c.volume_m3 += a.dot(b.cross(d)) / 6.;
        c.triangles += 1;
        c.bounds = c.bounds.union(bounds);
    }
    out
}

#[derive(Default)]
struct Counter {
    positions: HashSet<u32>,
    split: HashSet<[u32; 3]>,
    triangles: usize,
    area: f64,
}

impl Counter {
    fn cost(&self, source: &ReviewAsset) -> Cost {
        let topology_positions = if source.layout.join_seams {
            self.positions
                .iter()
                .map(|&i| io::point_key(source.input.mesh.positions[i as usize]))
                .collect::<HashSet<_>>()
                .len()
        } else {
            self.positions.len()
        };
        Cost {
            topology_positions,
            split_overhead: self.split.len().saturating_sub(topology_positions),
            triangles: self.triangles,
            positions: self.positions.len(),
            split_vertices: self.split.len(),
            area_m2: self.area,
        }
    }
}

impl Facts {
    pub fn measure(asset: &Asset) -> Result<Self> {
        let mut table = Labels::new(asset);
        let mesh = topology(asset, &table)?;
        let (mut report, blas) = rayon::join(
            || check_topology_with(&mesh, true, true),
            || {
                asset
                    .view_blas
                    .clone()
                    .map_or_else(|| MeshBlas::build(&mesh).map(Arc::new), Ok)
            },
        );
        let blas = blas?;
        if let Some(e) = report.invalid {
            return Err(e);
        }
        let labels = std::mem::take(&mut report.detail.component);
        let mut shells = components(asset, &blas, &labels);
        let mut issues = Issues::new();
        geometric_issues(
            &mesh,
            &blas,
            &mut shells,
            &labels,
            &report.detail.defects,
            &mut issues,
        );
        // Degenerate input must produce evidence, not abort the rest of QA.
        let mut redundant = None;
        if report.stats.degenerate_faces == 0 {
            let planes =
                planar_redundancy(&PolyMesh::default(), &mesh, &ProvenanceTable::default())?;
            redundant = Some(planes.redundant_triangles);
            for region in planes.regions {
                let i = region.face_indices[0] as usize;
                issues.entry("PLANAR_REDUNDANCY").or_default().record(
                    region.triangles - region.min_triangles,
                    &[i],
                    lint::center(blas.triangle(i)),
                );
            }
        }
        drop(mesh);
        let m = asset.mesh();
        let raw = &asset.source.layout;
        let mut missing_uv = Issue::default();
        let mut missing_normal = Issue::default();
        let mut used = vec![false; m.positions.len()];
        let mut attr_ids = HashMap::new();
        let mut splits = HashSet::new();
        let mut duplicates = HashMap::new();
        let mut by_part = table
            .parts
            .iter()
            .map(|_| Counter::default())
            .collect::<Vec<_>>();
        let mut by_group = table
            .groups
            .iter()
            .map(|_| Counter::default())
            .collect::<Vec<_>>();
        let mut min_area = f64::INFINITY;
        let mut min_dot = None::<f64>;
        let mut area = 0.;
        let uv0 = m.corner_uvs.get("uv0");
        for (face, &indices) in m.indices.iter().enumerate() {
            let (p, g) = table.runs[asset.runs[face]];
            let tri = blas.triangle(face);
            let mut key = tri.map(io::point_key);
            key.sort_unstable();
            if let Some(first) = duplicates.insert(key, face) {
                issues.entry("DUPLICATE_FACE").or_default().record(
                    1,
                    &[first, face],
                    lint::center(tri),
                );
            }
            let [a, b, c] = tri;
            let normal = (b - a).cross(c - a);
            let size = normal.length() * 0.5;
            min_area = min_area.min(size);
            area += size;
            let normal = normal.normalize_or_zero();
            for counter in [&mut by_part[p], &mut by_group[g]] {
                counter.triangles += 1;
                counter.area += size;
            }
            for (k, v) in indices.into_iter().enumerate() {
                let j = face * 3 + k;
                used[v as usize] = true;
                let pos = m.positions[v as usize];
                let n = m.corner_normals.get(j).copied();
                let [u, r] = raw.corner_refs.get(j).copied().unwrap_or_else(|| {
                    let uv = uv0.map_or(DVec2::ZERO, |x| x[j]);
                    let a = io::point_key(n.unwrap_or_default());
                    let next = attr_ids.len() as u32;
                    let id = *attr_ids
                        .entry((a, uv.to_array().map(f64::to_bits)))
                        .or_insert(next);
                    [
                        if uv0.is_some() { id } else { io::ABSENT },
                        if n.is_some() { id } else { io::ABSENT },
                    ]
                });
                if u == io::ABSENT {
                    missing_uv.record(1, &[face], pos);
                }
                if r == io::ABSENT {
                    missing_normal.record(1, &[face], pos);
                } else if let Some(n) = n {
                    if (n.length() - 1.).abs() > 1e-4
                        || raw.invalid_normals.binary_search(&j).is_ok()
                    {
                        issues
                            .entry("INVALID_NORMAL")
                            .or_default()
                            .record(1, &[face], pos);
                    } else {
                        let dot = n.dot(normal);
                        min_dot = Some(min_dot.map_or(dot, |d| d.min(dot)));
                        if dot < 0. {
                            issues
                                .entry("REVERSED_NORMAL")
                                .or_default()
                                .record(1, &[face], pos);
                        }
                    }
                }
                let key = [v, u, r];
                splits.insert(key);
                for counter in [&mut by_part[p], &mut by_group[g]] {
                    counter.positions.insert(v);
                    counter.split.insert(key);
                }
            }
        }
        let unused = used.iter().filter(|&&v| !v).count();
        for (g, c) in table.groups.iter_mut().zip(by_group) {
            g.cost = c.cost(&asset.source);
        }
        let parts: BTreeMap<_, _> = table
            .parts
            .into_iter()
            .zip(by_part)
            .map(|(p, c)| (p, c.cost(&asset.source)))
            .collect();
        let topology_positions = parts.values().map(|c| c.topology_positions).sum::<usize>();
        let split_overhead = parts.values().map(|c| c.split_overhead).sum::<usize>();
        let groups = table
            .groups
            .iter()
            .filter_map(|g| g.group.as_ref().map(|name| (&g.part, name)))
            .collect::<HashSet<_>>()
            .len();
        let cost = json!({"positions":m.positions.len(),"triangles":m.indices.len(),
            "uv_records":raw.uv_records,"normal_records":raw.normal_records,
            "split_vertices":splits.len(),"unused_positions":unused,"edges":report.detail.edges,
            "min_area_m2":min_area,"area_m2":area,"min_normal_dot":min_dot,
            "missing_uv_corners":missing_uv.count,"missing_normal_corners":missing_normal.count,
            "redundant_triangles":redundant,"groups":groups,
            "topology_positions":topology_positions,"split_overhead":split_overhead,
            "materials":asset.source.input.material_slots.len()});
        Ok(Self {
            blas,
            labels,
            components: shells,
            parts,
            groups: table.groups,
            cost,
            issues,
            missing_normal,
            missing_uv,
            contacts: vec![],
            interior: vec![],
            gap: None,
            hidden: None,
            visibility: None,
        })
    }

    pub fn spatial(&mut self, options: &Options) -> Result<()> {
        let gap = options.z_fighting_distance;
        if !gap.is_finite() || gap < 0. {
            return Err(invalid(
                "z_fighting_distance must be finite and nonnegative",
            ));
        }
        if self.gap != Some(gap) {
            self.contacts = lint::intersections(&self.blas, self.labels.len(), gap);
            self.interior = self.interior_hits();
            self.gap = Some(gap);
        }
        if options.hidden_candidates && self.hidden.is_none() {
            self.hidden = Some(lint::occluded_candidates(&self.blas, self.labels.len()));
        }
        Ok(())
    }

    fn interior_hits(&self) -> Vec<lint::Hit> {
        if self.components.len() < 2 {
            return vec![];
        }
        let key = |i: usize, j: usize| [i.min(j), i.max(j)];
        let mut seen = HashSet::new();
        for hit in &self.contacts {
            if hit.plane_gap.is_none() {
                let [a, b] = hit.faces.map(|i| self.labels[i]);
                seen.insert(key(a, b));
            }
        }
        let contained = |point| {
            self.blas
                .containing_components(point, lint::CROSSING_EPS, |i| self.labels[i])
        };
        let mut out = vec![];
        // An enclosed shell can have no surface crossings. On a connected
        // surface without crossings one interior witness is sufficient.
        for inner in &self.components {
            let face = inner.first_face;
            let point = lint::center(self.blas.triangle(face));
            for (b, other) in contained(point) {
                if b != inner.id && self.components[b].closed && seen.insert(key(inner.id, b)) {
                    out.push(lint::Hit {
                        faces: [face, other],
                        point,
                        plane_gap: None,
                        half_segment: DVec3::ZERO,
                    });
                }
            }
        }
        // Aligned boxes can overlap without any transversal crossing. A
        // triangle center can miss a narrow strip. Sample the actual clipped
        // overlap and verify strict containment on BOTH sides of the joint.
        for h in &self.contacts {
            let Some(gap) = h.plane_gap else { continue };
            let [a, b] = h.faces.map(|i| self.labels[i]);
            if a == b
                || seen.contains(&key(a, b))
                || !self.components[a].closed
                || !self.components[b].closed
            {
                continue;
            }
            let [na, nb] = h
                .faces
                .map(|i| spatial::triangle_normal(self.blas.triangle(i)));
            if gap <= lint::CROSSING_EPS && na.dot(nb) < 0. {
                continue;
            }
            let scale = self.components[a]
                .bounds
                .diagonal()
                .min(self.components[b].bounds.diagonal());
            let offset = gap + (scale * 1e-8).max(4. * lint::CROSSING_EPS);
            for point in [h.point, h.point - na * offset, h.point - nb * offset] {
                let hits = contained(point);
                if [a, b]
                    .iter()
                    .all(|target| hits.iter().any(|(c, _)| c == target))
                {
                    seen.insert(key(a, b));
                    out.push(lint::Hit {
                        faces: h.faces,
                        point,
                        plane_gap: None,
                        half_segment: DVec3::ZERO,
                    });
                    break;
                }
            }
        }
        out
    }
}
