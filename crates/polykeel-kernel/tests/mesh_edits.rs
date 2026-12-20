use polykeel_core::{DVec2, DVec3, DiagnosticCode, MaterialSlotId, PartId, PolykeelError};
use polykeel_kernel::*;
use polykeel_mesh::{CornerAttr, ExternalUvStream, MappingShape, PolyMesh, edge_key};
use std::collections::{BTreeMap, BTreeSet};

const EPS: f64 = 1e-10;

fn close(a: DVec3, b: DVec3) {
    assert!(a.distance(b) < EPS, "{a:?} != {b:?}");
}

fn strip() -> Generated {
    let vertices = (0..=4)
        .flat_map(|i| [-0.2, 0.2].map(|x| DVec3::new(x, 0., i as f64 / 2.)))
        .collect::<Vec<_>>();
    let quads = [0, 2, 4, 6].map(|a| vec![a, a + 2, a + 3, a + 1]);
    let mut g = poly_build(
        &vertices,
        &quads,
        &[vec!["start".into()], vec![], vec![], vec![]],
    )
    .unwrap();
    g.mesh = uv_project(
        &g,
        "uv0",
        UvMethod::Planar,
        DVec2::ONE,
        DVec3::ZERO,
        DVec3::Y,
        0.,
        None,
    )
    .unwrap();
    g.mesh.faces[0].material_slot = MaterialSlotId::new("paint").unwrap();
    g.mesh.uv_seams.insert((2, 3));
    g.mesh.hard_edges.insert((4, 5));
    g.mesh.edge_creases.insert((6, 7), 0.75);
    g.compute_vertex_normals().unwrap();
    g
}

fn oriented(mesh: &PolyMesh, expected: DVec3) {
    let tri = surface_trimesh(mesh).unwrap();
    let stats = tri.check_manifold_stats().unwrap();
    assert_eq!((stats.inconsistent_winding, stats.degenerate_faces), (0, 0));
    for &[a, b, c] in &tri.indices {
        let [a, b, c] = [a, b, c].map(|i| tri.positions[i as usize]);
        assert!((b - a).cross(c - a).dot(expected) > 0.);
    }
    assert!(
        tri.corner_normals
            .iter()
            .all(|n| (n.length() - 1.).abs() < EPS && n.dot(expected) > 0.)
    );
}

#[test]
fn straight_and_quarter_turn_preserve_sections_and_corner_data() {
    let g = strip();
    let line = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Z * 0.7, DVec3::Z * 2.]);
    let straight = line.deform(&g, DVec3::Z, [0., 2.], 0., 0.0005).unwrap();
    for (&a, &b) in straight.vertices.iter().zip(&g.vertices) {
        close(a, b);
    }
    let elbow = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Z, DVec3::Z + DVec3::X]);
    let bent = elbow.deform(&g, DVec3::Z, [0., 2.], 0., 0.0005).unwrap();
    let centers = [
        DVec3::ZERO,
        DVec3::Z * 0.5,
        DVec3::Z,
        DVec3::Z + 0.5 * DVec3::X,
        DVec3::Z + DVec3::X,
    ];
    let widths = [
        DVec3::X,
        DVec3::X,
        (DVec3::X - DVec3::Z).normalize(),
        -DVec3::Z,
        -DVec3::Z,
    ];
    for (i, section) in bent.vertices.chunks_exact(2).enumerate() {
        close((section[0] + section[1]) / 2., centers[i]);
        close(section[1] - section[0], 0.4 * widths[i]);
    }
    assert_eq!(bent.topology_hash(), g.topology_hash());
    assert_eq!(bent.corner_mapping_hash(), g.corner_mapping_hash());
    assert_eq!(bent.uv_seams, g.uv_seams);
    assert_eq!(bent.hard_edges, g.hard_edges);
    assert_eq!(bent.edge_creases, g.edge_creases);
    for (old, new) in g.faces.iter().zip(&bent.faces) {
        assert_eq!(old.material_slot, new.material_slot);
        assert_eq!(old.face_group, new.face_group);
        assert_eq!(old.provenance, new.provenance);
        for (a, b) in old.corners.iter().zip(&new.corners) {
            assert_eq!(a.uvs, b.uvs);
        }
    }
    assert_eq!(
        g.provenance.get(bent.faces[0].provenance).unwrap().tags,
        ["start"]
    );
    let bounds = surface_trimesh(&bent).unwrap().compute_aabb().unwrap();
    close(bounds.min, DVec3::new(-0.2, 0., 0.));
    close(bounds.max, DVec3::new(1., 0., 1.2));
    oriented(&bent, DVec3::Y);
    oriented(&straight, DVec3::Y);
    // Rotate out of the source plane. Old normals would point along +Y.
    let up = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Y * 4.]);
    let upright = up.deform(&g, DVec3::Z, [0., 2.], 0., 0.0005).unwrap();
    oriented(&upright, DVec3::X);
    close(
        (upright.vertices[8] + upright.vertices[9]) / 2.,
        DVec3::Y * 4.,
    );
}

#[test]
fn all_signed_axes_fit_and_cubic_distance_is_not_parameter() {
    for axis in [
        DVec3::X,
        DVec3::Y,
        DVec3::Z,
        -DVec3::X,
        -DVec3::Y,
        -DVec3::Z,
    ] {
        let width = if axis.x == 0. { DVec3::X } else { DVec3::Y };
        let points = [-1., 0., 1.]
            .into_iter()
            .flat_map(|s| [s * axis - width, s * axis + width])
            .collect::<Vec<_>>();
        let g = poly_build(&points, &[vec![0, 1, 3, 2], vec![2, 3, 5, 4]], &[]).unwrap();
        let same = CurvePath::Polyline(vec![-axis, axis])
            .deform(&g, axis, [-1., 1.], 0., 0.0005)
            .unwrap();
        for (&a, &b) in same.vertices.iter().zip(&points) {
            close(a, b);
        }
    }
    let g = strip();
    let z = DVec3::Z;
    let path = CurvePath::CubicBezier([DVec3::ZERO, 0.01 * z, 0.2 * z, 8. * z]);
    let fitted = path.deform(&g, z, [0., 2.], 0., 0.0005).unwrap();
    for (i, pair) in fitted.vertices.chunks_exact(2).enumerate() {
        assert!((pair[0].z - 2. * i as f64).abs() < 1e-8);
    }
    let cat = CurvePath::CatmullRom(vec![DVec3::ZERO, z, z + 2. * DVec3::X]);
    let samples = cat
        .sample_by_distance(PathSampling {
            distribution: PathDistribution::Count(5),
            closed: false,
            tension: 0.25,
            tolerance: 0.0005,
            frame: Some(FrameMode::Bishop),
            forward: z,
        })
        .unwrap();
    let fitted = cat.deform(&g, z, [0., 2.], 0.25, 0.0005).unwrap();
    for (pair, frame) in fitted.vertices.chunks_exact(2).zip(samples) {
        close((pair[0] + pair[1]) / 2., frame.position);
        close(
            pair[1] - pair[0],
            frame.rotation_xyzw.unwrap() * DVec3::X * 0.4,
        );
    }
}

#[test]
fn deformation_rejects_invalid_intervals_segments_and_undersampling() {
    let g = strip();
    let before = g.mesh.clone();
    let line = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Z]);
    for range in [[1., 1.], [2., 0.], [0., 1.], [0., f64::NAN]] {
        assert!(line.deform(&g, DVec3::Z, range, 0., 0.0005).is_err());
    }
    for end in [DVec3::Z, DVec3::ZERO] {
        let bad = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Z, end]);
        assert!(bad.deform(&g, DVec3::Z, [0., 2.], 0., 0.0005).is_err());
    }
    let curve = CurvePath::Polyline(vec![DVec3::ZERO, DVec3::Z, DVec3::Z + DVec3::X]);
    let sparse = make_box(DVec3::ZERO, DVec3::ONE, 0.).unwrap();
    assert!(
        curve
            .deform(&sparse, DVec3::Z, [0., 1.], 0., 0.0005)
            .is_err()
    );
    assert_eq!(g.mesh, before);
}

fn rings() -> Generated {
    let points = (0..16)
        .map(|i| {
            let a = (i % 8) as f64 * std::f64::consts::FRAC_PI_4;
            DVec3::new(a.cos(), a.sin(), (i / 8) as f64)
        })
        .collect::<Vec<_>>();
    let mut g = poly_build(&points, &[(0..8).rev().collect(), (8..16).collect()], &[]).unwrap();
    g.mesh = uv_project(
        &g,
        "uv0",
        UvMethod::Box,
        DVec2::ONE,
        DVec3::ZERO,
        DVec3::Y,
        0.,
        None,
    )
    .unwrap();
    g
}

#[test]
fn octagons_bridge_to_eight_oriented_quads_with_boundary_attributes() {
    let g = rings();
    let side = MaterialSlotId::new("side").unwrap();
    let first = (0..8).collect::<Vec<_>>();
    let second = [10, 9, 8, 15, 14, 13, 12, 11];
    let before = surface_trimesh(&g).unwrap().check_manifold_stats().unwrap();
    assert_eq!(before.boundary_edges, 16);
    let joined = bridge_loops(&g, &first, &second, 2, true, Some(&side), Some("join")).unwrap();
    assert_eq!(joined.vertices, g.vertices);
    assert_eq!(joined.faces.len(), 10);
    assert_eq!(&joined.faces[..2], &g.faces);
    assert_eq!(joined.uv_seams, g.uv_seams);
    for (i, f) in joined.faces[2..].iter().enumerate() {
        let j = i as u32;
        assert_eq!(f.vertices, [j, (j + 1) % 8, (j + 1) % 8 + 8, j + 8]);
        assert_eq!(f.material_slot, side);
        let origin = joined.provenance.get(f.provenance).unwrap();
        assert_eq!(origin.tags, ["join"]);
        assert_eq!(origin.role, "bridge");
        for (&v, c) in f.vertices.iter().zip(&f.corners) {
            let original = &g.faces[usize::from(v >= 8)];
            let index = original.vertices.iter().position(|&id| id == v).unwrap();
            assert_eq!(c.uvs, original.corners[index].uvs);
        }
    }
    let tri = surface_trimesh(&joined).unwrap();
    assert_eq!(tri.indices.len(), 28);
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    assert!((tri.signed_volume().unwrap() - 2. * 2_f64.sqrt()).abs() < EPS);
    let aligned = bridge_loops(
        &g,
        &first,
        &(8..16).collect::<Vec<_>>(),
        0,
        false,
        Some(&side),
        Some("join"),
    )
    .unwrap();
    assert_eq!(aligned.mesh, joined.mesh);
}

#[test]
fn bridge_rejects_ambiguous_incomplete_shared_and_branched_boundaries() {
    let mut g = rings();
    let (a, b) = ((0..8).collect::<Vec<_>>(), (8..16).collect::<Vec<_>>());
    let attempt =
        |m: &Generated, x: &[u32], y: &[u32], i, r| bridge_loops(m, x, y, i, r, None, None);
    for bad in [
        &b[..7],
        &[0, 9, 10, 11, 12, 13, 14, 15],
        &[8, 9, 9, 11, 12, 13, 14, 15],
        &[8, 10, 9, 11, 12, 13, 14, 15],
        &[8, 9, 10, 11, 12, 13, 14, 99],
    ] {
        assert!(attempt(&g, &a, bad, 0, false).is_err());
    }
    assert!(attempt(&g, &a, &b, 0, true).is_err());
    assert!(attempt(&g, &a, &b, 8, false).is_err());
    g.mesh
        .vertices
        .extend([DVec3::new(2., 0., 0.), DVec3::new(2., 1., 0.)]);
    let mut branch = g.faces[0].clone();
    branch.vertices = vec![0, 16, 17];
    branch.corners.truncate(3);
    g.mesh.faces.push(branch);
    let before = g.mesh.clone();
    assert!(attempt(&g, &a, &b, 0, false).is_err());
    assert_eq!(g.mesh, before);
}

fn half() -> Bisect<'static> {
    Bisect {
        point: DVec3::X * 0.5,
        normal: DVec3::X,
        keep_positive: true,
        keep_coplanar: true,
        cap: true,
        cap_material: None,
        tag: None,
    }
}

fn cube() -> Generated {
    make_box(DVec3::ZERO, DVec3::ONE, 0.).unwrap()
}

#[test]
fn bisected_cube_has_one_open_ring_or_closed_half_volume_on_either_side() {
    let g = cube();
    for keep_positive in [true, false] {
        let plane = Bisect {
            keep_positive,
            ..half()
        };
        let cut = bisect(&g, plane).unwrap();
        let tri = surface_trimesh(&cut).unwrap();
        assert_eq!(
            (cut.vertices.len(), cut.faces.len(), tri.indices.len()),
            (8, 6, 12)
        );
        assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
        assert!((tri.signed_volume().unwrap() - 0.5).abs() < EPS);
        let open = bisect(
            &g,
            Bisect {
                cap: false,
                ..plane
            },
        )
        .unwrap();
        let adj = open.adjacency().unwrap();
        let mut neighbors = BTreeMap::<u32, Vec<u32>>::new();
        for (&(a, b), hs) in &adj.incidence {
            if hs.len() == 1 {
                neighbors.entry(a).or_default().push(b);
                neighbors.entry(b).or_default().push(a);
                assert_eq!(
                    (open.vertices[a as usize].x, open.vertices[b as usize].x),
                    (0.5, 0.5)
                );
            }
        }
        assert_eq!(neighbors.len(), 4);
        assert!(neighbors.values().all(|ns| ns.len() == 2));
        let mut visited = BTreeSet::new();
        let mut stack = vec![*neighbors.keys().next().unwrap()];
        while let Some(id) = stack.pop() {
            if visited.insert(id) {
                stack.extend(&neighbors[&id]);
            }
        }
        assert_eq!(visited.len(), neighbors.len());
        let tri = surface_trimesh(&open).unwrap();
        assert_eq!(
            (
                tri.indices.len(),
                tri.check_manifold_stats().unwrap().boundary_edges
            ),
            (10, 4)
        );
    }
}

#[test]
fn split_corners_interpolate_locally_and_cap_owns_new_faces() {
    let mut g = cube();
    for (i, f) in g.mesh.faces.iter_mut().enumerate() {
        f.corners = f
            .vertices
            .iter()
            .map(|&id| {
                let p = g.mesh.vertices[id as usize];
                let v = i as f64;
                CornerAttr {
                    normal: Some(DVec3::new(p.x, 1. - p.x, 0.)),
                    color: Some([p.x as f32, 0., 0., 1.]),
                    uvs: BTreeMap::from([
                        ("uv0".into(), DVec2::new(2. * p.x + v, v)),
                        ("uv1".into(), DVec2::new(p.x + v, p.y)),
                    ]),
                }
            })
            .collect();
    }
    let edge = g
        .adjacency()
        .unwrap()
        .incidence
        .into_keys()
        .find(|&(a, b)| g.vertices[a as usize].x != g.vertices[b as usize].x)
        .unwrap();
    g.mesh.hard_edges.insert(edge);
    g.mesh.uv_seams.insert(edge);
    g.mesh.edge_creases.insert(edge, 0.7);
    let id = if g.vertices[edge.0 as usize].x == 1. {
        edge.0
    } else {
        edge.1
    };
    let origin = g.faces[0].provenance;
    g.vertex_provenance.insert(id, origin);
    let material = MaterialSlotId::new("fresh").unwrap();
    let cut = bisect(
        &g,
        Bisect {
            cap_material: Some(&material),
            tag: Some("mark"),
            ..half()
        },
    )
    .unwrap();
    let mut intersections = 0;
    let mut caps = 0;
    for f in &cut.faces {
        let r = cut.provenance.get(f.provenance).unwrap();
        if r.role == "cut" {
            caps += 1;
            assert_eq!(f.material_slot, material);
            assert_eq!(r.tags, ["mark", "cut_tag:mark"]);
            assert_eq!(f.corners.len(), 4);
            for (&v, c) in f.vertices.iter().zip(&f.corners) {
                assert!(
                    cut.faces
                        .iter()
                        .filter(|side| side.material_slot != material)
                        .any(|side| side
                            .vertices
                            .iter()
                            .zip(&side.corners)
                            .any(|(&a, b)| a == v && b.uvs == c.uvs))
                );
            }
        } else {
            let i = g
                .faces
                .iter()
                .position(|a| a.face_group == f.face_group)
                .unwrap() as f64;
            for (&v, c) in f.vertices.iter().zip(&f.corners) {
                let point = cut.vertices[v as usize];
                if point.x == 0.5 {
                    intersections += 1;
                    assert_eq!(r.mapping_shape, MappingShape::Split);
                    assert_eq!(c.uvs["uv0"], DVec2::new(1. + i, i));
                    assert_eq!(c.uvs["uv1"], DVec2::new(0.5 + i, point.y));
                    assert_eq!(c.color.unwrap()[0], 0.5);
                    close(c.normal.unwrap(), (DVec3::X + DVec3::Y).normalize());
                }
            }
        }
    }
    assert_eq!((intersections, caps), (8, 1));
    let (&(a, b), &weight) = cut.edge_creases.first_key_value().unwrap();
    assert_eq!(weight, 0.7);
    assert!(cut.uv_seams.contains(&edge_key(a, b)) && cut.hard_edges.contains(&edge_key(a, b)));
    assert_eq!(cut.vertex_provenance[&a], origin);
    close(cut.vertices[a as usize], g.vertices[id as usize]);
    close(
        cut.vertices[b as usize],
        g.vertices[id as usize] - 0.5 * DVec3::X,
    );
}

#[test]
fn bisect_handles_outside_coplanar_edges_and_rejects_open_caps() {
    let g = cube();
    assert_eq!(
        bisect(
            &g,
            Bisect {
                point: -DVec3::X,
                ..half()
            }
        )
        .unwrap()
        .mesh,
        g.mesh
    );
    assert!(
        bisect(
            &g,
            Bisect {
                point: 2. * DVec3::X,
                ..half()
            }
        )
        .is_err()
    );
    let touch = Bisect {
        point: DVec3::ZERO,
        ..half()
    };
    assert_eq!(bisect(&g, touch).unwrap().mesh, g.mesh);
    let open = bisect(
        &g,
        Bisect {
            keep_coplanar: false,
            ..touch
        },
    )
    .unwrap();
    assert_eq!(open.faces.len(), 5);
    for n in [DVec3::X - DVec3::Y, DVec3::ONE] {
        let cut = bisect(
            &g,
            Bisect {
                point: DVec3::splat(0.5),
                normal: n,
                ..half()
            },
        )
        .unwrap();
        let tri = surface_trimesh(&cut).unwrap();
        assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
        assert!((tri.signed_volume().unwrap() - 0.5).abs() < EPS);
    }
    let plane = make_grid(DVec2::splat(2.), 2, 1).unwrap();
    let before = plane.mesh.clone();
    assert!(bisect(&plane, half()).is_err());
    let open = bisect(
        &plane,
        Bisect {
            cap: false,
            ..half()
        },
    )
    .unwrap();
    assert_eq!(open.faces.len(), 1);
    assert_eq!(plane.mesh, before);
}

fn external(mesh: &mut Generated) {
    let count = mesh.faces.iter().map(|f| f.vertices.len()).sum::<usize>();
    let stream = ExternalUvStream {
        part: PartId::new("part").unwrap(),
        variant: "default".into(),
        topology_hash: mesh.topology_hash(),
        corner_mapping_hash: mesh.corner_mapping_hash(),
        values: vec![DVec2::ZERO; count],
        corner_indices: (0..count as u32).collect(),
    };
    mesh.mesh.external_uvs.insert("external".into(), stream);
}

#[test]
fn topology_changes_require_rebinding_and_leave_original_indices_intact() {
    let (mut g, mut r) = (cube(), rings());
    external(&mut g);
    external(&mut r);
    let before = (g.mesh.clone(), r.mesh.clone());
    for result in [
        bisect(&g, half()),
        bridge_loops(
            &r,
            &(0..8).collect::<Vec<_>>(),
            &(8..16).collect::<Vec<_>>(),
            0,
            false,
            None,
            None,
        ),
    ] {
        assert!(matches!(
            result,
            Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::UvRebindRequired,
                ..
            })
        ));
    }
    assert_eq!((g.mesh, r.mesh), before);
}

#[test]
fn projection_preserves_split_normals_and_untouched_shells() {
    let mut g = cube();
    g.mesh.hard_edges.clear();
    let m = auto_smooth(&g, 45.).unwrap();
    let shift = |mesh: &PolyMesh| {
        project_vertices(
            mesh,
            &(0..8).collect::<Vec<_>>(),
            Default::default(),
            0.,
            false,
            |p| Some((p - DVec3::Z, DVec3::Z)),
        )
        .unwrap()
        .0
    };
    let moved = shift(&m);
    assert_eq!(moved.faces, m.faces);
    assert!(moved.hard_edges.is_empty());

    let mut r = rings();
    r.compute_vertex_normals().unwrap();
    r.mesh.faces[1].corners[0].normal = Some((DVec3::X + DVec3::Z).normalize());
    let projected = shift(&r);
    assert_eq!(projected.faces[1], r.faces[1]);
}

#[test]
fn sparse_corner_colors_and_normals_interpolate_from_surface_defaults() {
    let mut g = strip();
    for f in &mut g.mesh.faces {
        for (c, &v) in f.corners.iter_mut().zip(&f.vertices) {
            let right = g.mesh.vertices[v as usize].x > 0.;
            c.color = right.then_some([0., 1., 1., 1.]);
            c.normal = right.then_some(DVec3::X);
        }
    }
    let part = bisect(
        &g,
        Bisect {
            point: DVec3::ZERO,
            cap: false,
            ..half()
        },
    )
    .unwrap();
    let mut cuts = 0;
    for f in &part.faces {
        for (c, &v) in f.corners.iter().zip(&f.vertices) {
            if part.vertices[v as usize].x == 0. {
                assert_eq!(c.color, Some([0.5, 1., 1., 1.]));
                close(c.normal.unwrap(), (DVec3::X + DVec3::Y).normalize());
                cuts += 1;
            }
        }
    }
    assert_eq!(cuts, 8);
}

#[test]
fn complementary_caps_conserve_volume_through_vertices_edges_and_interiors() {
    let g = cube();
    // 62 unoriented normals, each through the center and at two offsets.
    for x in -2..=2 {
        for y in -2..=2 {
            for z in -2..=2 {
                if (x, y, z) <= (0, 0, 0) {
                    continue;
                }
                let normal = DVec3::new(x as f64, y as f64, z as f64);
                for offset in [-0.25, 0., 0.25] {
                    let point = DVec3::splat(0.5) + normal.normalize() * offset;
                    let mut sum = 0.;
                    for keep_positive in [true, false] {
                        let plane = Bisect {
                            point,
                            normal,
                            keep_positive,
                            ..half()
                        };
                        let cut = bisect(&g, plane).unwrap_or_else(|e| panic!("{plane:?}: {e}"));
                        let tri = surface_trimesh(&cut).unwrap();
                        assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
                        let volume = tri.signed_volume().unwrap();
                        assert!(volume > 0. && volume < 1.);
                        sum += volume;
                    }
                    assert!((sum - 1.).abs() < EPS, "{normal:?} {offset}: {sum}");
                }
            }
        }
    }
}

#[test]
fn cap_disjoint_loops_separately_and_reject_nested_rings() {
    let pair = |scale: f64, shift: DVec3| {
        let g = cube();
        let mut vertices = g.vertices.clone();
        vertices.extend(g.vertices.iter().map(|p| *p * scale + shift));
        let faces = [0, 8]
            .into_iter()
            .flat_map(|base| {
                g.faces
                    .iter()
                    .map(move |f| f.vertices.iter().map(|&id| id + base).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        poly_build(&vertices, &faces, &[]).unwrap()
    };
    let separate = pair(1., 2. * DVec3::Y);
    let cut = bisect(&separate, half()).unwrap();
    assert_eq!(cut.faces.len(), 12);
    let tri = surface_trimesh(&cut).unwrap();
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    assert!((tri.signed_volume().unwrap() - 1.).abs() < EPS);
    let nested = pair(0.5, DVec3::splat(0.25));
    assert!(bisect(&nested, half()).is_err());
}
