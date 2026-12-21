//! Optional independent evidence. No source edits, material tests or pass/fail changes.
use super::*;
use polykeel_render::{
    HeadlessRenderer,
    visibility::{Seen, VisibilityPass},
};
mod automatic;
mod detail;
mod probes;
mod sampling;
use probes::AutoPoints;
use sampling::{Orbit, Projection, Surface, Tiles};

// Independent evidence bits in sampling.face_sources. Keep face_flags v1 stable.
const ORTHO: u8 = 1;
const MANUAL: u8 = 2;
const PERSPECTIVE: u8 = 4;
const TILE: u8 = 8;
const ORBIT: u8 = 16;
const AUTO: u8 = 32;
const REFINE: u8 = 64;
const DETAIL: u8 = 128;
const EXTERNAL: u8 = ORTHO | PERSPECTIVE | TILE | REFINE | DETAIL;
const PROBE: u8 = MANUAL | ORBIT | AUTO;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
enum Preset {
    Fast,
    #[default]
    Standard,
    Precise,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
enum Backend {
    #[default]
    Auto,
    Gpu,
    Cpu,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(skip)]
    automatic: bool,
    preset: Preset,
    backend: Backend,
    grid: Option<u32>,
    resolution: Option<u32>,
    exterior: bool,
    points: Vec<DVec3>,
    projection: Projection,
    fov_degrees: f64,
    tiles: Option<Tiles>,
    orbits: Vec<Orbit>,
    auto_points: Option<AutoPoints>,
    detail_rays: bool,
    two_sided: bool,
    containment: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic: false,
            preset: Preset::Standard,
            backend: Backend::Auto,
            grid: None,
            resolution: None,
            exterior: true,
            points: vec![],
            projection: Projection::Orthographic,
            fov_degrees: 60.,
            tiles: None,
            orbits: vec![],
            auto_points: None,
            detail_rays: false,
            two_sided: false,
            containment: false,
        }
    }
}

pub(super) struct Measurement {
    settings: Settings,
    flags: Vec<u8>,
    sources: Option<Vec<u8>>,
    stats: Value,
}

impl Settings {
    fn dimensions(&self) -> (u32, u32) {
        let (g, n) = match self.preset {
            Preset::Fast => (1, 512),
            Preset::Standard => (2, 1024),
            Preset::Precise => (4, 2048),
        };
        (
            if self.exterior {
                self.grid.unwrap_or(g)
            } else {
                0
            },
            self.resolution.unwrap_or(n),
        )
    }
    pub(super) fn validate(&self) -> Result<()> {
        if !self.exterior
            && (self.grid.is_some()
                || self.tiles.is_some()
                || self.detail_rays
                || self.projection != Projection::Orthographic
                || (self.points.is_empty() && self.orbits.is_empty() && self.auto_points.is_none()))
        {
            return Err(invalid(
                "exterior=false requires points, auto_points or orbits and no exterior sampling settings",
            ));
        }
        if !(15. ..=120.).contains(&self.fov_degrees) {
            return Err(invalid("fov_degrees must be in 15..120"));
        }
        let mut orbit_count = 0;
        for o in &self.orbits {
            orbit_count += o.validate()?;
            if orbit_count > 128 {
                return Err(invalid("at most 128 orbit cameras"));
            }
        }
        if let Some(t) = &self.tiles {
            t.validate()?;
        }
        if self.grid.is_some_and(|g| !(1..=4).contains(&g))
            || !(32..=2048).contains(&self.dimensions().1)
        {
            return Err(invalid(
                "visibility requires grid 1..4 and resolution 32..2048",
            ));
        }
        if self.points.len() > 128 || self.points.iter().any(|p| !p.is_finite()) {
            return Err(invalid(
                "visibility accepts at most 128 finite probe positions",
            ));
        }
        if let Some(a) = &self.auto_points {
            a.validate(self.points.len())?;
        }
        Ok(())
    }
    pub(super) fn measure(
        &self,
        f: &mut Facts,
        renderer: &mut Option<HeadlessRenderer>,
    ) -> Result<()> {
        if f.visibility.as_ref().is_some_and(|m| m.settings == *self) {
            return Ok(());
        }
        let (grid, n) = self.dimensions();
        let mut pass = VisibilityPass::prepare(
            (0..f.labels.len()).map(|i| f.blas.triangle(i)),
            n,
            self.two_sided,
        )?;
        let bounds = f
            .blas
            .bounds()
            .ok_or_else(|| invalid("empty visibility bounds"))?;
        let fov = self.fov_degrees;
        let mut meta = json!({"fov_degrees":fov,"projection":self.projection});
        let mut views = [0usize; 8];
        let generated = if self.automatic {
            let (positions, stats) = probes::discover(f, bounds, self.preset)?;
            meta["precision"] = json!(self.preset);
            meta["auto_points"] = stats;
            positions
        } else if let Some(settings) = &self.auto_points {
            let (positions, stats) = settings.generate(f, bounds)?;
            meta["auto_points"] = stats;
            positions
        } else {
            vec![]
        };
        // Higher resolution moves pixel centres. Keep the previous 98 x 1024
        // observations when upgrading a tiled review to the precise preset.
        let mut cameras = |p: &mut VisibilityPass, g: u32| -> Result<()> {
            if self.exterior && self.projection != Projection::Perspective {
                let start = p.view_count();
                p.sphere(g, None, ORTHO)?;
                views[0] += p.view_count() - start;
            }
            p.probes(&self.points, MANUAL)?;
            views[1] += self.points.len() * 6;
            if self.exterior && self.projection != Projection::Orthographic {
                let start = p.view_count();
                p.sphere(g, Some(fov), PERSPECTIVE)?;
                views[2] += p.view_count() - start;
                meta["sphere_distance_m"] =
                    json!(1.01 * p.radius_m() / (fov.to_radians() * 0.5).sin());
            }
            if !self.orbits.is_empty() {
                let mut eyes = vec![];
                for orbit in &self.orbits {
                    orbit.append(p, fov, &mut eyes)?;
                }
                views[4] += eyes.len();
                meta["orbit_eyes"] = json!(eyes);
            }
            p.probes(&generated, AUTO)?;
            views[5] += generated.len() * 6;
            Ok(())
        };
        cameras(&mut pass, grid)?;
        let standard = if self.tiles.is_some() && grid == 4 && n == 2048 {
            let mut lower = pass.empty_views();
            lower.resolution = 1024;
            cameras(&mut lower, 2)?;
            Some(lower)
        } else {
            None
        };
        let tile_resolution = self
            .tiles
            .as_ref()
            .map_or(n, |t| t.resolution.unwrap_or((2 * n).min(2048)));
        let mut detail_pass = (tile_resolution != n).then(|| pass.empty_views());
        let surface = if let Some(tiles) = &self.tiles {
            let cameras = detail_pass.as_mut().unwrap_or(&mut pass);
            cameras.resolution = tile_resolution;
            let start = cameras.view_count();
            let surface = Surface::append(tiles, bounds, cameras, fov)?;
            views[3] = cameras.view_count() - start;
            meta["tiles"] = surface.stats();
            meta["tiles"]["resolution"] = json!(tile_resolution);
            meta["tiles"]["standard_views"] =
                json!(standard.as_ref().map_or(0, VisibilityPass::view_count));
            Some(surface)
        } else {
            None
        };
        let mut fallback = None;
        let run = |p: &VisibilityPass,
                   renderer: &mut Option<HeadlessRenderer>,
                   cpu: bool|
         -> Result<Seen> {
            if cpu {
                return Ok(p.cpu());
            }
            if renderer.is_none() {
                *renderer = Some(HeadlessRenderer::new()?);
            }
            p.gpu(renderer.as_ref().unwrap())
        };
        let refine = self.tiles.as_ref().map_or(0, |t| t.refine);
        let mut sample = |cpu: bool| -> Result<(Seen, usize)> {
            let mut seen = run(&pass, renderer, cpu)?;
            let mut accumulate = |camera_set: &VisibilityPass, masks: &mut [u8]| -> Result<()> {
                let additional = run(camera_set, renderer, cpu)?;
                for (mask, more) in masks.iter_mut().zip(additional.flags) {
                    *mask |= more;
                }
                Ok(())
            };
            if let Some(lower) = &standard {
                accumulate(lower, &mut seen.flags)?;
            }
            if let Some(extra) = &detail_pass {
                accumulate(extra, &mut seen.flags)?;
            }
            if let Some(surface) = &surface
                && refine > 0
            {
                let mut extra = pass.empty_views();
                extra.resolution = tile_resolution;
                surface.refine(f, &seen.flags, refine, &mut extra, fov)?;
                if extra.view_count() > 0 {
                    accumulate(&extra, &mut seen.flags)?;
                }
                return Ok((seen, extra.view_count()));
            }
            Ok((seen, 0))
        };
        // Auto fallback replays both stages so a result never mixes backends.
        let (mut seen, extra) = match sample(self.backend == Backend::Cpu) {
            Err(e) if self.backend == Backend::Auto => {
                fallback = Some(e.to_string());
                sample(true)?
            }
            result => result?,
        };
        views[6] = extra;
        if self.detail_rays {
            meta["rays_traced"] = json!(detail::protect(f, &pass, &mut seen.flags, self.two_sided));
        }
        let flags: Vec<_> = seen
            .flags
            .iter()
            .map(|&s| u8::from(s & EXTERNAL != 0) | (u8::from(s & PROBE != 0) << 1))
            .collect();
        let count = |mask: u8| flags.iter().filter(|&&x| x & mask != 0).count();
        let total = seen.flags.len();
        let mut stats = json!({
            "backend":seen.backend, "grid":grid, "resolution":n, "two_sided":self.two_sided,
            "exterior_views":views[0]+views[2]+views[3]+views[6], "point_views":views[1]+views[4]+views[5],
            "exterior_seen":count(1),"point_seen":count(2),"seen":count(3),"unseen":total-count(3),
            "triangles":total
        });
        if !seen.adapter.is_empty() {
            stats["adapter"] = json!(seen.adapter);
        }
        if let Some(reason) = fallback {
            stats["fallback"] = json!(reason);
        }
        let extended = self.automatic
            || self.tiles.is_some()
            || self.auto_points.is_some()
            || self.detail_rays
            || !self.orbits.is_empty()
            || self.projection != Projection::Orthographic;
        if extended {
            let names = [
                "orthographic",
                "manual",
                "perspective",
                "tiles",
                "orbits",
                "auto_points",
                "refine",
                "detail_rays",
            ];
            for (i, name) in names.into_iter().enumerate() {
                let bit = 1u8 << i;
                let observed = seen.flags.iter().filter(|&&s| s & bit != 0).count();
                let added = seen
                    .flags
                    .iter()
                    .filter(|&&s| s & bit != 0 && s & (bit - 1) == 0)
                    .count();
                meta["groups"][name] = json!({"views":views[i],"seen":observed,"added":added});
            }
            stats["sampling"] = meta;
        }
        let mut flags = flags;
        if self.containment {
            mark_contained(f, &mut flags);
            stats["contained_unseen"] = json!(flags.iter().filter(|&&x| x & 8 != 0).count());
        }
        f.visibility = Some(Measurement {
            settings: self.clone(),
            sources: extended.then_some(seen.flags),
            flags,
            stats,
        });
        Ok(())
    }
}

/// Additional evidence only. A closed shell can still describe an accessible room.
/// A strictly interior triangle lies in every inward half-space of the same
/// consistently oriented host. For concave shells this tests only their kernel.
/// Limit hosts to small solids, reusing the existing triangle BVH for broad phase.
fn mark_contained(f: &Facts, flags: &mut [u8]) {
    const CLEARANCE: f64 = 0.001;
    let mut eligible: Vec<_> = f
        .components
        .iter()
        .map(|c| {
            c.closed
                && c.volume_m3 > 0.
                && c.triangles <= 128
                && c.bounds.size().min_element() > 2. * CLEARANCE
        })
        .collect();
    for hit in &f.contacts {
        let [a, b] = hit.faces.map(|i| f.labels[i]);
        if a == b && hit.plane_gap.is_none() {
            eligible[a] = false;
        }
    }
    let mut planes = vec![Vec::new(); eligible.len()];
    for (i, &host) in f.labels.iter().enumerate() {
        if eligible[host] {
            let t = f.blas.triangle(i);
            planes[host].push((t[0], spatial::triangle_normal(t)));
        }
    }
    for host in f.components.iter().filter(|c| eligible[c.id]) {
        let inside = spatial::expanded(host.bounds, -CLEARANCE);
        for i in f.blas.query_aabb(inside) {
            if flags[i] != 0 || f.labels[i] == host.id {
                continue;
            }
            let t = f.blas.triangle(i);
            if t.iter()
                .all(|&v| v.cmpgt(inside.min).all() && v.cmplt(inside.max).all())
                && planes[host.id]
                    .iter()
                    .all(|&(p, n)| t.iter().all(|&v| (v - p).dot(n) < -CLEARANCE))
            {
                flags[i] |= 8;
            }
        }
    }
}

impl Measurement {
    pub(super) fn report(
        &self,
        ray: Option<&[usize]>,
        details: bool,
        out: &mut Value,
    ) -> Vec<usize> {
        let mut stats = self.stats.clone();
        let mut flags = self.flags.clone();
        let ids = if let Some(ray) = ray {
            for &i in ray {
                flags[i] |= 4;
            }
            stats["ray_candidates"] = json!(ray.len());
            stats["selection"] = json!("intersection");
            ray.iter()
                .copied()
                .filter(|&i| self.flags[i] & 3 == 0)
                .collect()
        } else {
            stats["selection"] = json!("unseen");
            (0..flags.len()).filter(|&i| flags[i] & 3 == 0).collect()
        };
        if details {
            stats["face_flags"] = json!(flags);
            if let Some(s) = &self.sources {
                stats["sampling"]["face_sources"] = json!(s);
            }
        }
        out["visibility"] = stats;
        ids
    }
}
