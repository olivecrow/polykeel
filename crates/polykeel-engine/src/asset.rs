//! Immutable source review for standalone files or buffer arrays. There is
//! one session entry point for both CLI jobs and repeated SDK requests.
use super::*;
pub use io::exact_coordinates;
use io::{ReviewAsset, Surface};
use polykeel_lint::asset as lint;
use spatial::MeshBlas;
use std::collections::HashMap;
mod facts;
mod policy;
mod preview;
mod visibility;
use facts::Facts;
pub use policy::Options;
pub use preview::{Captures, Preview};

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Input {
    File(PathBuf),
    Indexed(Box<io::IndexedAsset>),
}

pub(crate) struct Asset {
    source: ReviewAsset,
    /// Source triangle -> surface run. Never infer a shell from this.
    runs: Vec<usize>,
    facts: Option<Facts>,
    view_blas: Option<Arc<MeshBlas>>,
    batches: Option<Vec<preview::Batch>>,
    captures: frames::Frames<(polykeel_render::RenderConfig, Option<String>)>,
}

impl Asset {
    fn surface(&self, face: usize) -> &Surface {
        &self.source.layout.surfaces[self.runs[face]]
    }

    fn mesh(&self) -> &TriMesh {
        &self.source.input.mesh
    }

    /// A reflected node changes front face orientation in world space.
    /// Only derived inspection data changes order.
    fn order(&self, face: usize) -> [usize; 3] {
        if self
            .surface(face)
            .placement
            .as_ref()
            .is_some_and(|p| p.world.determinant() < 0.)
        {
            [0, 2, 1]
        } else {
            [0, 1, 2]
        }
    }

    /// A view-only request need not build manifold or planar reports. When
    /// QA follows it, both work on the same ordered world triangles.
    fn view_queries(&mut self) -> Result<Arc<MeshBlas>> {
        if let Some(facts) = &self.facts {
            return Ok(facts.blas.clone());
        }
        if let Some(blas) = &self.view_blas {
            return Ok(blas.clone());
        }
        let mesh = self.mesh();
        let reversed;
        let source = if self
            .source
            .layout
            .surfaces
            .iter()
            .any(|s| self.order(s.first)[1] == 2)
        {
            reversed = TriMesh {
                positions: mesh.positions.clone(),
                indices: mesh
                    .indices
                    .iter()
                    .enumerate()
                    .map(|(i, t)| self.order(i).map(|j| t[j]))
                    .collect(),
                ..Default::default()
            };
            &reversed
        } else {
            mesh
        };
        let blas = Arc::new(MeshBlas::build(source)?);
        self.view_blas = Some(blas.clone());
        Ok(blas)
    }

    fn face_sample(&self, face: usize) -> Result<Value> {
        let m = self.mesh();
        let t = *m
            .indices
            .get(face)
            .ok_or_else(|| invalid("source triangle out of range"))?;
        let start = 3 * face;
        let slice = start..start + 3;
        let surface = self.surface(face);
        let mut out = json!({"face":face,"part":surface.part,"group":surface.group,
            "material":surface.material,"material_index":surface.material_index,
            "pivot":surface.pivot,"indices":t,"positions":t.map(|i|m.positions[i as usize])});
        if let Some(s) = m.sources.get(face) {
            out["polygon"] = json!(s.face);
        }
        if !m.corner_normals.is_empty() {
            out["normals"] = json!(m.corner_normals[slice.clone()]);
        }
        for (key, uv) in &m.corner_uvs {
            out["uv"][key] = json!(uv[slice.clone()]);
        }
        for (key, uv) in &self.source.input.partial_uvs {
            out["uv"][key] = json!(uv[slice.clone()]);
        }
        if !self.source.layout.corner_refs.is_empty() {
            out["attribute_indices"] = json!(
                self.source.layout.corner_refs[slice]
                    .iter()
                    .map(|v| v.map(|i| (i != io::ABSENT).then_some(i)))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(p) = &surface.placement {
            out["placement"] = json!(p);
        }
        if let Some(f) = &self.facts {
            out["component"] = json!(f.labels[face]);
        }
        Ok(out)
    }
}

impl Session {
    pub fn has_asset(&self) -> bool {
        self.asset.is_some()
    }

    /// A file inspect needs both the device and the subject. Stage them
    /// independently; failed reads and unavailable GPUs leave the caller intact.
    pub fn load_for_inspection(&mut self, input: Input, preview: &Preview) -> Result<LoadResult> {
        self.check_replace(false, None)?;
        if self.renderer.is_some() {
            return self.load_asset(input, false, None);
        }
        let revision = self.revision;
        let (loaded, renderer) = rayon::join(
            || {
                let mut staged = Session {
                    revision,
                    ..Self::default()
                };
                let info = staged.load_asset(input, false, None)?;
                let a = staged.asset.as_mut().unwrap();
                preview.queries(a)?;
                if preview.needs_full_mesh() {
                    a.prepare_batches()?;
                }
                Ok::<_, PolykeelError>((staged, info))
            },
            polykeel_render::HeadlessRenderer::new,
        );
        let (mut staged, info) = loaded?;
        staged.renderer = Some(renderer?);
        *self = staged;
        Ok(info)
    }

    /// Publish a new subject only after its first set of images has been
    /// published. A failed preview must keep the old revision and geometry.
    pub fn inspect_source(
        &mut self,
        input: Input,
        replace: bool,
        base_revision: Option<Revision>,
        preview: Preview,
        base: &Path,
        out: &Path,
    ) -> Result<(LoadResult, Captures)> {
        self.check_replace(replace, base_revision)?;
        if out.exists() {
            return Err(invalid("use a new preview directory"));
        }
        let had_device = self.renderer.is_some();
        let mut staged = Self {
            revision: self.revision,
            renderer: self.renderer.take(),
            ..Self::default()
        };
        let result = staged
            .load_for_inspection(input, &preview)
            .and_then(|info| {
                let captures = staged.inspect_asset(preview, base, out)?;
                Ok((info, captures))
            });
        if result.is_ok() {
            *self = staged;
        } else if had_device {
            self.renderer = staged.renderer;
        }
        result
    }

    pub fn load_asset(
        &mut self,
        input: Input,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<LoadResult> {
        self.check_replace(replace, base_revision)?;
        let source = match input {
            Input::File(path) => io::read_review_asset(&path)?,
            Input::Indexed(data) => data.read(None)?,
        };
        let warnings = source.layout.warnings.clone();
        let mesh = &source.input.mesh;
        let input_hash = mesh.geometry_hash()?;
        let summary = EvalSummary {
            total_vertices: mesh.positions.len(),
            total_triangles: mesh.indices.len(),
            ..Default::default()
        };
        let runs = source
            .layout
            .surfaces
            .iter()
            .enumerate()
            .flat_map(|(i, s)| std::iter::repeat_n(i, s.triangles))
            .collect::<Vec<_>>();
        if runs.len() != mesh.indices.len() {
            return Err(invalid("incomplete source surface map"));
        }
        let revision = Revision(self.revision.0 + 1);
        self.replace_subject();
        self.revision = revision;
        self.asset = Some(Asset {
            source,
            runs,
            facts: None,
            view_blas: None,
            batches: None,
            captures: Default::default(),
        });
        self.last = Some(summary);
        Ok(LoadResult {
            scene_id: "asset".into(),
            revision,
            input_hash,
            warnings,
        })
    }

    pub fn asset_faces(&self, faces: &[usize]) -> Result<Vec<Value>> {
        if faces.len() > 64 {
            return Err(invalid("select at most 64 source triangles per query"));
        }
        let asset = self
            .asset
            .as_ref()
            .ok_or_else(|| invalid("load an asset first"))?;
        faces.iter().map(|&face| asset.face_sample(face)).collect()
    }

    pub fn check_asset(&mut self, options: &Options, details: bool) -> Result<Value> {
        let asset = self
            .asset
            .as_mut()
            .ok_or_else(|| invalid("load an asset first"))?;
        if let Some(settings) = &options.visibility {
            settings.validate()?;
        }
        if asset.facts.is_none() {
            asset.facts = Some(Facts::measure(asset)?);
        }
        let facts = asset.facts.as_mut().unwrap();
        facts.spatial(options)?;
        if let Some(settings) = &options.visibility {
            settings.measure(facts, &mut self.renderer)?;
        }
        policy::report(asset, options, details)
    }
}
