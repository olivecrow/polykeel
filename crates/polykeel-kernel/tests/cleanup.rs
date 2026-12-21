use polykeel_core::{DVec2 as U, DVec3 as V, MaterialSlotId};
use polykeel_kernel::*;

fn options() -> CleanupOptions {
    CleanupOptions {
        weld: true,
        repair: true,
        dissolve: true,
        preserve_face_ids: false,
    }
}
fn sheet(gap: f64) -> Generated {
    let mut post = poly_build(
        &[
            V::ZERO,
            V::X,
            V::Y,
            V::X + V::Y,
            V::X + V::splat(gap),
            V::Y + V::splat(gap),
            V::Z * 4.,
        ],
        &[vec![0, 1, 2], vec![4, 3, 5]],
        &[],
    )
    .unwrap();
    post.mesh = uv_project(
        &post,
        "uv0",
        UvMethod::Planar,
        U::ONE,
        V::ZERO,
        V::Z,
        0.,
        None,
    )
    .unwrap();
    post
}

#[test]
fn exact_stitch_dissolve_and_unused_repair_form_a_fixed_point() {
    let post = sheet(0.);
    let before = post.mesh.clone();
    let (clean, stats) = cleanup(&post, options()).unwrap();
    assert_eq!(post.mesh, before);
    assert_eq!(
        stats,
        CleanupStats {
            welded_vertices: 2,
            dissolved_edges: 1,
            removed_unused: 1,
            removed_faces: 0
        }
    );
    assert_eq!((clean.faces.len(), clean.vertices.len()), (1, 4));
    assert_eq!(clean.faces[0].vertices.len(), 4);
    for (&id, c) in clean.faces[0].vertices.iter().zip(&clean.faces[0].corners) {
        assert_eq!(c.uvs["uv0"], clean.vertices[id as usize].truncate());
    }
    let (again, second) = cleanup(&clean, options()).unwrap();
    assert_eq!(clean.mesh, again.mesh);
    assert_eq!(second, CleanupStats::default());
    let mut broken = post.clone();
    let mut f = broken.faces[0].clone();
    f.vertices = vec![7, 8, 9];
    broken.mesh.vertices.extend([V::Z, V::Z * 2., V::Z * 3.]);
    broken.mesh.faces.push(f);
    let (fixed, report) = cleanup(&broken, options()).unwrap();
    assert_eq!(report.removed_faces, 1);
    assert_eq!(fixed.mesh, clean.mesh);
}

#[test]
fn submillimeter_gaps_and_split_boundaries_are_untouched() {
    for case in ["gap", "hard", "seam", "material", "uv", "normal", "crease"] {
        let mut g = sheet(if case == "gap" { 0.00001 } else { 0. });
        match case {
            "hard" => {
                g.mesh.hard_edges.insert((1, 2));
            }
            "seam" => {
                g.mesh.uv_seams.insert((4, 5));
            }
            "crease" => {
                g.mesh.edge_creases.insert((1, 2), 0.5);
            }
            "material" => g.mesh.faces[1].material_slot = MaterialSlotId::new("edge").unwrap(),
            "uv" => {
                g.mesh.faces[1].corners[0]
                    .uvs
                    .insert("uv0".into(), U::new(3., 4.));
            }
            "normal" => g.mesh.faces[1].corners[0].normal = Some(V::X),
            _ => {}
        }
        let (fixed, stats) = cleanup(
            &g,
            CleanupOptions {
                repair: false,
                ..options()
            },
        )
        .unwrap();
        assert_eq!(stats, CleanupStats::default(), "{case}");
        assert_eq!(fixed.mesh, g.mesh, "{case}");
    }
}

#[test]
fn never_dissolve_marked_or_non_affine_diagonals() {
    let (base, _) = cleanup(
        &sheet(0.),
        CleanupOptions {
            dissolve: false,
            ..options()
        },
    )
    .unwrap();
    for case in [
        "hard",
        "seam",
        "crease",
        "material",
        "uv",
        "non-affine",
        "strict",
    ] {
        let mut g = base.clone();
        match case {
            "hard" => {
                g.mesh.hard_edges.insert((1, 2));
            }
            "seam" => {
                g.mesh.uv_seams.insert((1, 2));
            }
            "crease" => {
                g.mesh.edge_creases.insert((1, 2), 0.5);
            }
            "material" => g.mesh.faces[1].material_slot = MaterialSlotId::new("edge").unwrap(),
            "uv" => {
                g.mesh.faces[1].corners[0]
                    .uvs
                    .insert("uv0".into(), U::splat(0.1));
            }
            "non-affine" => {
                g.mesh.faces[0].corners[0]
                    .uvs
                    .insert("uv0".into(), U::splat(0.1));
            }
            _ => {}
        }
        let (fixed, stats) = cleanup(
            &g,
            CleanupOptions {
                preserve_face_ids: case == "strict",
                ..options()
            },
        )
        .unwrap();
        assert_eq!(stats, CleanupStats::default(), "{case}");
        assert_eq!(fixed.mesh, g.mesh, "{case}");
    }
}
