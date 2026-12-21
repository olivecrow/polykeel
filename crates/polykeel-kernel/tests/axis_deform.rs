use polykeel_core::DVec3 as V;
use polykeel_kernel::{AxisDeform::*, *};
use std::f64::consts::FRAC_PI_2;

#[test]
fn identity_is_exact_and_a_tight_bend_is_rejected() {
    let mut post = make_box(V::ZERO, V::ONE, 0.).unwrap();
    post.mesh = weighted_normals(&post).unwrap();
    post.mesh = uv_project(
        &post,
        "saved",
        UvMethod::Box,
        glam::DVec2::ONE,
        V::ZERO,
        V::Y,
        0.,
        None,
    )
    .unwrap();
    for mode in [
        Bend {
            angle_deg: 0.,
            toward: V::Z,
        },
        Twist { angle_deg: 0. },
        Taper { end_scale: 1. },
    ] {
        assert_eq!(
            deform_axis(&post, V::X, V::ONE, [-1., 0.], mode).unwrap(),
            post.mesh
        );
        assert!(deform_axis(&post, V::X, V::ZERO, [1., 1.], mode).is_err());
    }
    assert!(
        deform_axis(
            &post,
            V::X,
            V::ZERO,
            [0., 1.],
            Bend {
                angle_deg: 90.,
                toward: V::Z
            }
        )
        .is_err()
    );
    assert!(
        deform_axis(
            &post,
            V::X,
            V::ZERO,
            [0., 1.],
            Bend {
                angle_deg: 90.,
                toward: -V::X
            }
        )
        .is_err()
    );
    assert!(deform_axis(&post, V::Y, V::ZERO, [0., 1.], Taper { end_scale: 0. }).is_err());
}

#[test]
fn quarter_arc_end_frame_continuation_and_negative_axis() {
    let pivot = V::new(2., 3., 4.);
    let start = 0.25;
    let end = start + FRAC_PI_2;
    let rail = make_box(pivot + V::Y * 0.2, V::new(0.1, end + 0.3 - 0.2, 0.2), 0.).unwrap();
    let curved = deform_axis(
        &rail,
        V::Y,
        pivot,
        [start, end],
        Bend {
            angle_deg: 90.,
            toward: V::X,
        },
    )
    .unwrap();
    let taper = deform_axis(&rail, V::Y, pivot, [start, end], Taper { end_scale: 0.5 }).unwrap();
    let twist = deform_axis(
        &rail,
        -V::Y,
        pivot,
        [-end, -start],
        Twist { angle_deg: 90. },
    )
    .unwrap();
    for (i, p) in rail.vertices.iter().enumerate() {
        let q = *p - pivot;
        if q.y < start {
            assert_eq!(curved.vertices[i], *p);
            assert_eq!(taper.vertices[i], *p);
            assert!(twist.vertices[i].abs_diff_eq(pivot + V::new(-q.z, q.y, q.x), 1e-12));
        } else {
            assert!(
                curved.vertices[i].abs_diff_eq(pivot + V::new(1.3, start + 1. - q.x, q.z), 1e-12)
            );
            assert!(
                taper.vertices[i].abs_diff_eq(pivot + V::new(q.x * 0.5, q.y, q.z * 0.5), 1e-12)
            );
            assert_eq!(twist.vertices[i], *p);
        }
    }
}
