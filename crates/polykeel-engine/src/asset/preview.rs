//! Map a small view list to the shared renderer. Only the first subject
//! frames each camera. All lights, modes and comparisons replay that snapshot.
use super::*;
use polykeel_render as r;
use std::sync::atomic::{AtomicU64, Ordering};
mod material;
pub(super) use material::Batch;
use material::Material;

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Origin {
    TopLeft,
    BottomLeft,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    SimpleLit,
    Clay,
    Wireframe,
    Normal,
    FaceNormal,
    Material,
}

impl Mode {
    fn apply(self, cfg: &mut r::RenderConfig) {
        cfg.mode = match self {
            Self::SimpleLit | Self::Clay | Self::Wireframe => r::RenderMode::Clay,
            Self::Normal | Self::FaceNormal => r::RenderMode::FaceNormal,
            Self::Material => r::RenderMode::MaterialPreview,
        };
        if matches!(self, Self::SimpleLit) {
            cfg.style = r::RenderStyle::SimpleLit;
        }
        cfg.monochrome = matches!(self, Self::Clay | Self::Wireframe);
        cfg.corner_normals = self == Self::Normal;
        // Depth-tested lines over the visible surface. No rear edges bleeding through.
        cfg.wire.enabled = self == Self::Wireframe;
        cfg.wire.scope = r::WireScope::Triangle;
        cfg.wire.width_px = 0.85;
        cfg.wire.opacity = 0.8;
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Direction {
    Name(String),
    Vector(DVec3),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Focus {
    vertex: Option<u32>,
    edge: Option<[u32; 2]>,
    part: Option<String>,
    group: Option<String>,
    face: Option<usize>,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Blend {
    Pair,
    Alpha,
    Outline,
    Difference,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Overlay {
    path: PathBuf,
    blend: Blend,
    opacity: Option<f32>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Reference {
    Pair(PathBuf),
    Overlay(Overlay),
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Camera {
    name: Option<String>,
    direction: Option<Direction>,
    target: Option<DVec3>,
    focus: Option<Focus>,
    #[serde(default)]
    isolate: bool,
    #[serde(default)]
    context_rings: u32,
    ray_origin: Option<DVec3>,
    distance: Option<f64>,
    fov_deg: Option<f64>,
    size: Option<[u32; 2]>,
    reference: Option<Reference>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum View {
    Named(String),
    Camera(Box<Camera>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    asset: Option<PathBuf>,
    materials: Option<BTreeMap<String, Material>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Comparison {
    Path(PathBuf),
    Variant(Variant),
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preview {
    views: Vec<View>,
    modes: Vec<Mode>,
    size: [u32; 2],
    lights: Vec<DVec3>,
    distance: Option<f64>,
    fov_deg: f64,
    target: Option<DVec3>,
    uv_origin: Option<Origin>,
    materials: BTreeMap<String, Material>,
    compare: Vec<Comparison>,
    measure_distance: bool,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            views: vec![View::Named("iso_fr".into())],
            modes: vec![Mode::Clay],
            size: [512, 512],
            lights: vec![DVec3::new(-0.74, 0.95, 0.64)],
            distance: None,
            fov_deg: 40.,
            target: None,
            uv_origin: None,
            materials: BTreeMap::new(),
            compare: vec![],
            measure_distance: false,
        }
    }
}

#[derive(Serialize)]
pub struct Captures {
    pub paths: Vec<PathBuf>,
    pub manifest: PathBuf,
    /// Files reused byte-for-byte from this loaded asset. This counter is
    /// kept out of the deterministic artifact manifest.
    pub reused_images: usize,
    pub adapter: String,
    pub backend: String,
    pub warnings: BTreeSet<String>,
}

struct Frame<'a> {
    selection: Option<Subset>,
    name: &'a str,
    config: r::RenderConfig,
    hit: Option<usize>,
    reference: Option<&'a Reference>,
}

impl Preview {
    pub(super) fn needs_full_mesh(&self) -> bool {
        self.views
            .iter()
            .any(|v| !matches!(v,View::Camera(c) if c.isolate))
    }
    pub(super) fn queries(&self, a: &mut Asset) -> Result<Option<Arc<MeshBlas>>> {
        let measure = self.measure_distance
            || self
                .views
                .iter()
                .any(|v| matches!(v,View::Camera(c) if c.ray_origin.is_some()));
        measure.then(|| a.view_queries()).transpose()
    }

    fn frames(&self, a: &Asset, blas: Option<&MeshBlas>) -> Result<Vec<Frame<'_>>> {
        let n = [
            self.views.len(),
            self.modes.len(),
            self.lights.len(),
            self.compare.len() + 1,
        ]
        .into_iter()
        .fold(1usize, usize::saturating_mul);
        if n == 0 || n > 256 {
            return Err(invalid("expected 1 to 256 captures in one request"));
        }
        if self.lights.iter().any(|v| v.try_normalize().is_none()) {
            return Err(invalid("invalid light direction"));
        }
        self.views
            .iter()
            .map(|view| {
                let default = Camera::default();
                let (name, direction, camera) = match view {
                    View::Named(s) => (s.as_str(), inspect::direction(s)?, &default),
                    View::Camera(c) => {
                        let (label, d) = match &c.direction {
                            Some(Direction::Name(s)) => (s.as_str(), inspect::direction(s)?),
                            Some(Direction::Vector(d)) => {
                                ("custom", r::CameraDirection::Custom(*d))
                            }
                            None => ("front", r::CameraDirection::Front),
                        };
                        (c.name.as_deref().unwrap_or(label), d, c.as_ref())
                    }
                };
                let element=camera.focus.as_ref().is_some_and(|f|f.vertex.is_some()||f.edge.is_some());
                if camera.context_rings>0 && !camera.isolate {return Err(invalid("context_rings requires isolate=true"));}
                let selection=if camera.isolate||element{
                    if !self.compare.is_empty() || self.modes.contains(&Mode::Material) || !self.materials.is_empty() || self.uv_origin.is_some() {
                        return Err(invalid("asset selection requires one subject and geometry modes without material overrides"));
                    }
                    let focus=camera.focus.as_ref().ok_or_else(||invalid("isolate requires focus"))?;
                    Some(Subset::select(a,focus,camera.isolate,camera.context_rings)?)
                }else{None};
                let focus=if let Some(s)=&selection{Some(s.bounds)}else{
                camera
                    .focus
                    .as_ref()
                    .map(|focus| -> Result<Aabb3> {
                        if focus.part.is_none() && focus.group.is_none() && focus.face.is_none() {
                            return Err(invalid("focus requires a part, group or face"));
                        }
                        // For an exact source face, avoid scanning the other
                        // triangles. Labels are uniform within each source run.
                        let matches = |s: &Surface| {
                            focus.part.as_ref().is_none_or(|p| *p == s.part)
                                && focus
                                    .group
                                    .as_ref()
                                    .is_none_or(|g| Some(g) == s.group.as_ref())
                        };
                        let bounds = |t: &[u32; 3]| {
                            Aabb3::from_points(&t.map(|v| a.mesh().positions[v as usize])).unwrap()
                        };
                        if let Some(face) = focus.face {
                            return a
                                .mesh()
                                .indices
                                .get(face)
                                .filter(|_| matches(a.surface(face)))
                                .map(bounds)
                                .ok_or_else(|| invalid("focus matched no source triangles"));
                        }
                        a.source
                            .layout
                            .surfaces
                            .iter()
                            .filter(|s| matches(s))
                            .flat_map(|s| &a.mesh().indices[s.first..s.first + s.triangles])
                            .map(bounds)
                            .reduce(Aabb3::union)
                            .ok_or_else(|| invalid("focus matched no source triangles"))
                    })
                    .transpose()?
                };
                if [
                    focus.is_some(),
                    camera.target.is_some(),
                    camera.ray_origin.is_some(),
                ]
                .into_iter()
                .filter(|x| *x)
                .count()
                    > 1
                {
                    return Err(invalid("choose focus, ray_origin or target"));
                }
                let hit = if let Some(origin) = camera.ray_origin {
                    let query = blas.ok_or_else(|| invalid("missing surface query"))?;
                    Some(
                        query
                            .raycast(origin, -direction.vector()?, f64::INFINITY)
                            .ok_or_else(|| invalid("view ray missed the asset"))?,
                    )
                } else {
                    None
                };
                let target = hit
                    .map(|h| h.position)
                    .or(camera.target)
                    .or(self.target.filter(|_| focus.is_none()));
                let [w, h] = camera.size.unwrap_or(self.size);
                if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
                    return Err(invalid("invalid preview size"));
                }
                let preset = match [w, h] {
                    [1920, 1080] => r::CapturePreset::Showcase1080,
                    [1024, 1024] => r::CapturePreset::Review1024,
                    _ => r::CapturePreset::Custom(w, h),
                };
                let mut config = r::RenderConfig {
                    preset,
                    target,
                    focus,
                    camera: r::CameraSpec {
                        direction,
                        projection: r::Projection::Perspective,
                        distance: camera.distance.or(self.distance),
                        fov_deg: camera.fov_deg.unwrap_or(self.fov_deg),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                if let Some(s)=&selection {
                    config.highlight_vertices.extend(s.vertex);
                    config.highlight_edges.extend(s.edge);
                }
                Ok(Frame {
                    selection,
                    name,
                    hit: hit.map(|h| h.triangle),
                    config,
                    reference: match view {
                        View::Camera(v) => v.reference.as_ref(),
                        _ => None,
                    },
                })
            })
            .collect()
    }
}

impl Reference {
    fn compare(
        &self,
        renderer: &mut r::HeadlessRenderer,
        scene: &r::RenderScene,
        cfg: &r::RenderConfig,
        base: &Path,
        source: &[u8],
    ) -> Result<Vec<u8>> {
        match self {
            Reference::Pair(p)
            | Reference::Overlay(Overlay {
                path: p,
                blend: Blend::Pair,
                ..
            }) => r::reference_pair(&base.join(p), source),
            Reference::Overlay(m) => {
                let mut scene = scene.clone();
                let blend = match m.blend {
                    Blend::Outline => r::BlendMode::Outline,
                    Blend::Difference => r::BlendMode::Difference,
                    _ => r::BlendMode::Alpha,
                };
                scene.ref_images.push(r::RenderRefImage::CameraOverlay {
                    id: "photo".into(),
                    path: base.join(&m.path),
                    opacity: m.opacity.unwrap_or(if matches!(m.blend, Blend::Alpha) {
                        0.5
                    } else {
                        1.
                    }),
                    blend,
                    depth_mode: r::DepthMode::Overlay,
                    fit: r::ImageFit::Contain,
                });
                Ok(renderer.capture(&scene, cfg)?.png)
            }
        }
    }
}

impl Session {
    pub fn inspect_asset(&mut self, preview: Preview, base: &Path, out: &Path) -> Result<Captures> {
        let a = self
            .asset
            .as_mut()
            .ok_or_else(|| invalid("load an asset first"))?;
        if out.exists() {
            return Err(invalid("use a new preview directory"));
        }
        let mut prepare = || {
            let queries = preview.queries(a)?;
            let frames = preview.frames(a, queries.as_deref())?;
            if frames
                .iter()
                .any(|f| f.selection.as_ref().is_none_or(|s| !s.isolate))
            {
                a.prepare_batches()?;
            }
            Ok::<_, PolykeelError>((queries, frames))
        };
        let (queries, frames) = if self.renderer.is_some() {
            prepare()?
        } else {
            let (prepared, renderer) = rayon::join(prepare, r::HeadlessRenderer::new);
            let prepared = prepared?;
            self.renderer = Some(renderer?);
            prepared
        };
        let use_maps = preview.modes.contains(&Mode::Material);
        let parent = out
            .parent()
            .ok_or_else(|| invalid("missing preview directory"))?;
        fs::create_dir_all(parent).map_err(invalid)?;
        let renderer = self.renderer.as_mut().unwrap();
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let tmp = parent.join(format!(
            ".preview-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&tmp).map_err(invalid)?;
        let mut write = || -> Result<Captures> {
            let mut captures = Captures {
                paths: vec![],
                manifest: out.join("captures.json"),
                reused_images: 0,
                adapter: renderer.adapter_info().name.clone(),
                backend: format!("{:?}", renderer.adapter_info().backend),
                warnings: a.source.layout.warnings.iter().cloned().collect(),
            };
            let mut queue = frames::Queue::default();
            // Only immutable, map-free subjects can reuse complete images.
            // Mutable external textures, comparisons and overlays always go
            // through the renderer, including texture metadata checks.
            let reusable = !use_maps && preview.materials.is_empty() && preview.compare.is_empty();
            let many = frames.len() * preview.modes.len() * preview.lights.len() > 1;
            let mut locks = vec![None; frames.len()];
            let mut measurements = vec![];
            let mut entries = vec![];
            for index in 0..=preview.compare.len() {
                let (asset, materials) = match index.checked_sub(1).map(|j| &preview.compare[j]) {
                    None => (None, &preview.materials),
                    Some(Comparison::Path(p)) => (Some(p), &preview.materials),
                    Some(Comparison::Variant(v)) => (
                        v.asset.as_ref(),
                        v.materials.as_ref().unwrap_or(&preview.materials),
                    ),
                };
                let scene = if let Some(path) = asset {
                    let mut other = Session::new();
                    captures.warnings.extend(
                        other
                            .load_asset(Input::File(base.join(path)), false, None)?
                            .warnings,
                    );
                    other.asset.as_mut().unwrap().scene(
                        materials,
                        base,
                        preview.uv_origin,
                        use_maps,
                    )?
                } else if frames
                    .iter()
                    .all(|f| f.selection.as_ref().is_some_and(|s| s.isolate))
                {
                    r::RenderScene::default()
                } else {
                    a.scene(materials, base, preview.uv_origin, use_maps)?
                };
                for (view, frame) in frames.iter().enumerate() {
                    let subset = frame
                        .selection
                        .as_ref()
                        .filter(|s| s.isolate)
                        .map(|s| s.scene(a))
                        .transpose()?;
                    let scene = subset.as_ref().unwrap_or(&scene);
                    let mut cfg = frame.config.clone();
                    for (m, &mode) in preview.modes.iter().enumerate() {
                        mode.apply(&mut cfg);
                        for (l, &light) in preview.lights.iter().enumerate() {
                            cfg.key_light = Some(light);
                            cfg.camera.locked = locks[view].clone();
                            // Use a stable path for each output before scheduling compression.
                            let suffix = format!("v{view:02}-m{m}-l{l}");
                            let stem = format!("a{index}-{suffix}");
                            let path = format!("{stem}.png");
                            let cache_key =
                                (cfg.clone(), frame.selection.as_ref().map(|s| s.key.clone()));
                            let key = (reusable && frame.reference.is_none()).then_some(&cache_key);
                            let async_png =
                                many && preview.compare.is_empty() && frame.reference.is_none();
                            let output = frames::Output {
                                cache: &mut a.captures,
                                key,
                                path: Some(tmp.join(&path)),
                                parallel: async_png,
                            };
                            let (capture, reused) = queue.capture(renderer, scene, &cfg, output)?;
                            captures.reused_images += usize::from(reused);
                            captures.warnings.extend(capture.warnings);
                            if locks[view].is_none() {
                                if let Some(blas) = &queries {
                                    let v = &capture.camera.views[0];
                                    let nearest = blas
                                        .closest_point(v.eye)
                                        .ok_or_else(|| invalid("empty asset"))?;
                                    let hit=frame.hit.map(|id| {
                                        let s=a.surface(id);
                                        json!({"face":id,"part":s.part,"group":s.group,"position":v.target})
                                    });
                                    measurements
                                        .push(json!({"view":view,"hit":hit,"nearest":nearest,
                                        "distance_m":v.eye.distance(nearest)}));
                                }
                                locks[view] = Some(capture.camera);
                            }
                            cfg.camera.locked = locks[view].clone();
                            let mut record = json!({"asset":index,"view":view,"name":frame.name,
                                "mode":mode,"light":light,"size":[capture.width,capture.height],
                                "samples":capture.samples,"path":path});
                            if let Some(s) = &frame.selection {
                                record["selection"] = json!({"isolate":s.isolate,"context_rings":s.rings,"focus":s.focus,
                                 "rendered_triangles":if s.isolate{s.faces.len()}else{a.mesh().indices.len()}});
                            }
                            captures.paths.push(out.join(&path));
                            if index != 0 {
                                let first = fs::read(tmp.join(format!("a0-{suffix}.png")))
                                    .map_err(invalid)?;
                                let diff = r::diff_images(&first, capture.png.bytes()?)?;
                                let name = format!("{stem}-diff.png");
                                fs::write(tmp.join(&name), diff).map_err(invalid)?;
                                captures.paths.push(out.join(&name));
                                record["diff"] = json!(name);
                            }
                            if let Some(reference) = frame.reference {
                                let image = reference.compare(
                                    renderer,
                                    scene,
                                    &cfg,
                                    base,
                                    capture.png.bytes()?,
                                )?;
                                let name = format!("{stem}-reference.png");
                                fs::write(tmp.join(&name), image).map_err(invalid)?;
                                captures.paths.push(out.join(&name));
                                record["reference"] = json!(name);
                            }
                            entries.push(record);
                        }
                    }
                }
            }
            queue.finish(&mut a.captures)?;
            fs::write(tmp.join("captures.json"),serde_json::to_vec_pretty(&json!({
                "cameras":locks,"measurements":measurements,"captures":entries,"adapter":captures.adapter,"backend":captures.backend,
                "warnings":captures.warnings
            })).map_err(invalid)?).map_err(invalid)?;
            fs::rename(&tmp, out).map_err(invalid)?;
            Ok(captures)
        };
        let result = write();
        if result.is_err() {
            let _ = fs::remove_dir_all(&tmp);
        }
        result
    }
}

/// Source triangle and position indices match asset_faces, including split seams.
struct Subset {
    faces: BTreeSet<usize>,
    vertex: Option<DVec3>,
    edge: Option<(DVec3, DVec3)>,
    bounds: Aabb3,
    isolate: bool,
    rings: u32,
    focus: Value,
    key: String,
}
impl Subset {
    fn select(a: &Asset, f: &Focus, isolate: bool, rings: u32) -> Result<Self> {
        let n = usize::from(f.vertex.is_some())
            + usize::from(f.edge.is_some())
            + usize::from(f.face.is_some());
        if n > 1 || (n == 0 && f.part.is_none() && f.group.is_none()) {
            return Err(invalid(
                "choose part/group or a single face, vertex or edge",
            ));
        }
        if rings > 32 || (n == 0 && rings > 0) {
            return Err(invalid(
                "use 0..32 context rings with one face, vertex or edge",
            ));
        }
        let mesh = a.mesh();
        let permitted = |i: usize| {
            let s = a.surface(i);
            f.part.as_ref().is_none_or(|p| *p == s.part)
                && f.group.as_ref().is_none_or(|g| Some(g) == s.group.as_ref())
        };
        let p = |v: u32| {
            mesh.positions
                .get(v as usize)
                .copied()
                .ok_or_else(|| invalid("unknown focus vertex"))
        };
        let vertex = f.vertex.map(p).transpose()?;
        let edge = if let Some([i, j]) = f.edge {
            if i == j {
                return Err(invalid("focus edge requires two distinct position indices"));
            }
            Some((p(i)?, p(j)?))
        } else {
            None
        };
        let mut faces = BTreeSet::new();
        let mut vs = BTreeSet::<u32>::new();
        vs.extend(f.vertex);
        vs.extend(f.edge.into_iter().flatten());
        if let Some(i) = f.face {
            let tri = mesh
                .indices
                .get(i)
                .filter(|_| permitted(i))
                .ok_or_else(|| invalid("unknown focus face"))?;
            faces.insert(i);
            vs.extend(tri);
        } else if n == 0 {
            for (i, t) in mesh.indices.iter().enumerate() {
                if permitted(i) {
                    faces.insert(i);
                    vs.extend(t);
                }
            }
        } else if !mesh
            .indices
            .iter()
            .enumerate()
            .any(|(i, t)| vs.iter().all(|x| t.contains(x)) && permitted(i))
        {
            return Err(invalid(
                "focus vertex or edge not on requested source surface",
            ));
        }
        for _ in 0..rings {
            let old = faces.len();
            for (i, t) in mesh.indices.iter().enumerate() {
                if !faces.contains(&i) && t.iter().any(|v| vs.contains(v)) && permitted(i) {
                    faces.insert(i);
                }
            }
            if old == faces.len() {
                break;
            }
            for &i in &faces {
                vs.extend(mesh.indices[i]);
            }
        }
        let bounds = vs
            .iter()
            .map(|&i| {
                let p = mesh.positions[i as usize];
                Aabb3 { min: p, max: p }
            })
            .reduce(Aabb3::union)
            .ok_or_else(|| invalid("focus matched no source triangles"))?;
        let focus = json!(f);
        let key = json!([focus, isolate, rings]).to_string();
        Ok(Self {
            faces,
            vertex,
            edge,
            bounds,
            isolate,
            rings,
            focus,
            key,
        })
    }
    fn scene(&self, a: &Asset) -> Result<r::RenderScene> {
        let mut scene = r::RenderScene::default();
        for reverse in [false, true] {
            let indices = self
                .faces
                .iter()
                .copied()
                .filter(|&i| (a.order(i)[1] == 2) == reverse);
            let mut mesh = inspect::face_subset(a.mesh(), indices, true);
            if mesh.indices.is_empty() {
                continue;
            }
            if reverse {
                mesh.reverse_order();
            }
            let id = format!("selection_{}", usize::from(reverse));
            scene.instances.push(r::RenderInstance {
                part_id: PartId::new(&id)?,
                id,
                world_aabb: self.bounds,
                transform: Transform3::default(),
                mesh: Arc::new(mesh),
                control_mesh: None,
                material: Default::default(),
                part_color: [1.; 4],
                vertex_weights: None,
                visible: true,
            });
        }
        Ok(scene)
    }
}
