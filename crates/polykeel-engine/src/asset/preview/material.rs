use super::*;

#[derive(Deserialize)]
#[serde(untagged)]
enum Color {
    Map(PathBuf),
    Factor([f32; 4]),
    Rgb([f32; 3]),
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Channel {
    R,
    G,
    B,
    A,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packed {
    path: PathBuf,
    channel: Channel,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar {
    Map(PathBuf),
    Packed(Packed),
    Factor(f32),
}

impl Scalar {
    fn apply(&self, base: &Path, texture: &mut Option<PathBuf>, channel: &mut u8) -> Result<f32> {
        *texture = None;
        *channel = 0;
        match self {
            Self::Factor(x) if (0.0..=1.0).contains(x) => return Ok(*x),
            Self::Factor(_) => return Err(invalid("material factor outside 0..1")),
            Self::Map(path) => *texture = Some(base.join(path)),
            Self::Packed(m) => {
                *texture = Some(base.join(&m.path));
                *channel = m.channel as u8;
            }
        }
        Ok(1.)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Material {
    base_color: Option<Color>,
    normal: Option<PathBuf>,
    metallic: Option<Scalar>,
    roughness: Option<Scalar>,
    smoothness: Option<Scalar>,
    ao: Option<Scalar>,
    invert_normal_y: Option<bool>,
}
impl Material {
    fn apply(&self, m: &mut r::RenderMaterial, base: &Path) -> Result<()> {
        if let Some(color) = &self.base_color {
            m.albedo_texture = None;
            m.base_color = match color {
                Color::Factor(rgba) => *rgba,
                Color::Rgb([x, y, z]) => [*x, *y, *z, 1.],
                Color::Map(path) => {
                    m.albedo_texture = Some(base.join(path));
                    [1.; 4]
                }
            };
            if !m.base_color.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(invalid("base_color must be linear 0..1"));
            }
        }
        if let Some(path) = &self.normal {
            m.normal_texture = Some(base.join(path));
        }
        if let Some(invert) = self.invert_normal_y {
            m.invert_normal_y = invert;
        }
        if let Some(x) = &self.metallic {
            m.metallic = x.apply(base, &mut m.metallic_texture, &mut m.scalar_channels[1])?;
        }
        if let Some(x) = &self.ao {
            if matches!(x, Scalar::Factor(_)) {
                return Err(invalid("ao requires an image"));
            }
            x.apply(base, &mut m.ao_texture, &mut m.scalar_channels[2])?;
        }
        if self.smoothness.is_some() && self.roughness.is_some() {
            return Err(invalid("choose roughness or smoothness"));
        }
        if let Some(x) = self.roughness.as_ref().or(self.smoothness.as_ref()) {
            m.roughness = x.apply(base, &mut m.roughness_texture, &mut m.scalar_channels[0])?;
            m.smoothness_map = self.smoothness.is_some();
            if m.smoothness_map && m.roughness_texture.is_none() {
                m.roughness = 1. - m.roughness;
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Batch {
    name: Option<String>,
    index: Option<usize>,
    instance: r::RenderInstance,
}

impl Asset {
    pub(in crate::asset) fn prepare_batches(&mut self) -> Result<()> {
        if self.batches.is_none() {
            let mut grouped = BTreeMap::<_, Vec<usize>>::new();
            for (i, s) in self.source.layout.surfaces.iter().enumerate() {
                let key = (
                    &s.part,
                    &s.material,
                    s.material_index,
                    self.order(s.first)[1] == 2,
                );
                grouped.entry(key).or_default().push(i);
            }
            let mut batches = Vec::new();
            for ((_, name, index, reverse), runs) in grouped {
                let first = self.source.layout.surfaces[runs[0]].first;
                let triangles = runs.iter().flat_map(|&i| {
                    let s = &self.source.layout.surfaces[i];
                    s.first..s.first + s.triangles
                });
                let mut mesh = inspect::face_subset(self.mesh(), triangles.clone(), true);
                // Another material may lack UVs. Require complete UVs only
                // on the triangles that actually sample a map.
                for (channel, stream) in &self.source.input.partial_uvs {
                    if let Some(uvs) = triangles
                        .clone()
                        .flat_map(|i| stream[i * 3..i * 3 + 3].iter().copied())
                        .collect::<Option<Vec<_>>>()
                    {
                        mesh.corner_uvs.insert(channel.clone(), uvs);
                    }
                }
                if reverse {
                    mesh.reverse_order();
                }
                let material = self
                    .mesh()
                    .face_materials
                    .get(first)
                    .and_then(|slot| self.source.input.materials.get(slot))
                    .map(inspect::render_material)
                    .unwrap_or_default();
                let id = format!("batch_{}", batches.len());
                let instance = r::RenderInstance {
                    part_id: PartId::new(&id)?,
                    id,
                    world_aabb: mesh
                        .compute_aabb()
                        .ok_or_else(|| invalid("empty material batch"))?,
                    transform: Transform3::default(),
                    mesh: Arc::new(mesh),
                    control_mesh: None,
                    material,
                    part_color: [1.; 4],
                    vertex_weights: None,
                    visible: true,
                };
                batches.push(Batch {
                    name: name.clone(),
                    index,
                    instance,
                });
            }
            self.batches = Some(batches);
        }
        Ok(())
    }

    pub(super) fn scene(
        &mut self,
        materials: &BTreeMap<String, Material>,
        base: &Path,
        origin: Option<Origin>,
        use_maps: bool,
    ) -> Result<r::RenderScene> {
        self.prepare_batches()?;
        let flip_v = matches!(origin, Some(Origin::BottomLeft))
            || (origin.is_none() && self.source.layout.format != "glb");
        let mut scene = r::RenderScene::default();
        let mut seen = BTreeSet::new();
        for b in self.batches.as_ref().unwrap() {
            let mut i = b.instance.clone();
            let m = &mut i.material;
            m.flip_v = flip_v;
            let index = b.index.map(|x| format!("#{x}"));
            for key in [Some("*"), b.name.as_deref(), index.as_deref()]
                .into_iter()
                .flatten()
            {
                if let Some(value) = materials.get(key) {
                    value.apply(m, base)?;
                    seen.insert(key.to_owned());
                }
            }
            // Sampling a V-up image reverses the derived bitangent.
            m.invert_normal_y ^= flip_v;
            if use_maps
                && !i.mesh.corner_uvs.contains_key("uv0")
                && [
                    &m.albedo_texture,
                    &m.normal_texture,
                    &m.metallic_texture,
                    &m.roughness_texture,
                    &m.ao_texture,
                ]
                .iter()
                .any(|t| t.is_some())
            {
                return Err(invalid("material maps require complete authored UVs"));
            }
            scene.instances.push(i);
        }
        if let Some(key) = materials.keys().find(|k| !seen.contains(*k)) {
            return Err(invalid(format!("unknown material {key}")));
        }
        Ok(scene)
    }
}
