//! Portable ID/depth fallback. No image files, materials or lighting.
use super::{Seen, VisibilityPass};
use glam::{DVec4, Mat4, Vec3, Vec4};

pub(super) fn run(pass: &VisibilityPass) -> Seen {
    // Keep depth and ID buffers private to each worker (at most 4 x 32 MiB).
    // OR only resolved IDs, never depth fragments from unfinished views.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4)
        .min(pass.views.len().div_ceil(4))
        .max(1);
    let flags = if workers == 1 || pass.resolution < 256 {
        render(pass, 0, 1)
    } else {
        std::thread::scope(|scope| {
            let mut handles = vec![];
            let mut deferred = vec![];
            for index in 1..workers {
                match std::thread::Builder::new()
                    .spawn_scoped(scope, move || render(pass, index, workers))
                {
                    Ok(h) => handles.push(h),
                    Err(_) => deferred.push(index),
                }
            }
            let mut flags = render(pass, 0, workers);
            for other in handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .chain(deferred.into_iter().map(|i| render(pass, i, workers)))
            {
                for (mask, bits) in flags.iter_mut().zip(other) {
                    *mask |= bits;
                }
            }
            flags
        })
    };
    Seen {
        flags,
        backend: "cpu".into(),
        adapter: String::new(),
    }
}

fn render(pass: &VisibilityPass, first: usize, stride: usize) -> Vec<u8> {
    let n = pass.resolution as usize;
    let mut ids = vec![u32::MAX; n * n];
    let mut depth = vec![0f32; n * n];
    let mut flags = vec![0; pass.vertices.len() / 3];
    for i in (first..pass.views.len()).step_by(stride) {
        let m = &pass.views[i];
        let mat = Mat4::from_cols_array_2d(m);
        ids.fill(u32::MAX);
        depth.fill(0.);
        for (id, v) in pass.vertices.chunks_exact(3).enumerate() {
            let clip = [0, 1, 2].map(|k| mat * Vec3::from_array(v[k]).extend(1.));
            if clip.iter().all(|p| p.w < p.z)
                || clip.iter().all(|p| p.x > p.w)
                || clip.iter().all(|p| p.y > p.w)
                || clip.iter().all(|p| p.x < -p.w)
                || clip.iter().all(|p| p.y < -p.w)
            {
                continue;
            }
            let project = |p: Vec4| {
                let q = p.truncate() / p.w;
                Vec3::new(
                    (q.x + 1.) * (n as f32 * 0.5),
                    (q.y + 1.) * (n as f32 * 0.5),
                    q.z,
                )
            };
            let mut draw = |tri: [Vec4; 3]| {
                raster(
                    tri.map(project),
                    id as u32,
                    n,
                    pass.two_sided,
                    &mut ids,
                    &mut depth,
                )
            };
            if clip
                .iter()
                .all(|p| p.w >= p.z && p.x.abs() <= p.w && p.y.abs() <= p.w)
            {
                draw(clip);
            } else {
                clip_and_draw(clip, draw);
            }
        }
        let bit = pass.masks[i];
        for &id in &ids {
            if id != u32::MAX {
                flags[id as usize] |= bit;
            }
        }
    }
    flags
}

/// A wall crossing the eye can otherwise project millions of pixels beyond
/// the viewport. Clip in homogeneous space before division. Interpolate in
/// f64 so cancellation at the near plane cannot open large cracks in walls.
fn clip_and_draw(tri: [Vec4; 3], mut draw: impl FnMut([Vec4; 3])) {
    let mut polygon = [DVec4::ZERO; 8];
    polygon[..3].copy_from_slice(&tri.map(|p| p.as_dvec4()));
    let mut n = 3;
    for plane in [
        DVec4::W - DVec4::Z,
        DVec4::W + DVec4::X,
        DVec4::W - DVec4::X,
        DVec4::W + DVec4::Y,
        DVec4::W - DVec4::Y,
    ] {
        let mut next = [DVec4::ZERO; 8];
        let mut len = 0;
        let mut a = polygon[n - 1];
        let mut da = plane.dot(a);
        for &b in &polygon[..n] {
            let db = plane.dot(b);
            if (da < 0. && db > 0.) || (db < 0. && da > 0.) {
                next[len] = a.lerp(b, da / (da - db));
                len += 1;
            }
            if db >= 0. {
                next[len] = b;
                len += 1;
            }
            a = b;
            da = db;
        }
        if len < 3 {
            return;
        }
        polygon = next;
        n = len;
    }
    for j in 2..n {
        draw([polygon[0], polygon[j - 1], polygon[j]].map(|p| p.as_vec4()));
    }
}

fn raster(
    [a, b, c]: [Vec3; 3],
    id: u32,
    n: usize,
    two_sided: bool,
    ids: &mut [u32],
    depth: &mut [f32],
) {
    let e = b - a;
    let f = c - a;
    let area = e.x * f.y - e.y * f.x;
    if area == 0. || (!two_sided && area < 0.) {
        return;
    }
    let lo = a.min(b).min(c).floor().max(Vec3::ZERO);
    let hi = a.max(b).max(c).ceil().min(Vec3::splat(n as f32));
    let inv = 1. / area;
    for y in lo.y as usize..hi.y as usize {
        let dy = y as f32 + 0.5 - a.y;
        for x in lo.x as usize..hi.x as usize {
            let dx = x as f32 + 0.5 - a.x;
            let u = (dx * f.y - dy * f.x) * inv;
            let v = (dy * e.x - dx * e.y) * inv;
            if u >= 0. && v >= 0. && u + v <= 1. {
                let z = a.z + u * e.z + v * f.z;
                let k = y * n + x;
                if z > depth[k] {
                    depth[k] = z;
                    ids[k] = id;
                }
            }
        }
    }
}
