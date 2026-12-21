//! Keep unfinished outputs beside their destination until the entire job succeeds.
use super::{Failure, Job, Report, Result, check_cancel};
use crate::tool;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MANIFEST: &str = "keel_result.json";
pub struct Stage {
    dir: PathBuf,
    destination: PathBuf,
    committed: bool,
}

fn ensure_free(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            Err(Failure::invalid("OUTPUT_EXISTS", "Choose a new destination").at("output_dir"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
impl Stage {
    pub fn save_scene(session: &polykeel_engine::Session, path: &Path) -> Result<Vec<String>> {
        ensure_free(path)?;
        let stage = Self::new(path)?;
        let files = session
            .write_scene_bundle(stage.path())
            .map_err(|e| Failure::runtime("SCENE_SAVE", e))?;
        stage.finish()?;
        Ok(files)
    }
    fn finish(mut self) -> Result<()> {
        check_cancel()?;
        ensure_free(&self.destination)?;
        fs::rename(&self.dir, &self.destination)?;
        self.committed = true;
        Ok(())
    }
    pub fn for_job(job: &Job) -> Result<Option<Self>> {
        let Some(path) = &job.output else {
            return Ok(None);
        };
        ensure_free(path)?;
        if job.preview {
            return Ok(None);
        }
        Self::new(path).map(Some)
    }
    fn new(path: &Path) -> Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            Failure::invalid("INVALID_OUTPUT", "Expected a new directory").at("output_dir")
        })?;
        fs::create_dir_all(parent)?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = parent.join(format!(
            ".{}-{}-{nonce}.tmp",
            tool::NAME,
            std::process::id()
        ));
        fs::create_dir(&dir)?;
        Ok(Self {
            dir,
            destination: path.to_path_buf(),
            committed: false,
        })
    }
    pub fn path(&self) -> &Path {
        &self.dir
    }
    pub fn publish(self, job: &Job, report: &Report) -> Result<Vec<Value>> {
        check_cancel()?;
        let mut files = Vec::new();
        list(&self.dir, &self.dir, &mut files)?;
        files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
        let mut compact = Vec::new();
        for (kind, path) in &report.files {
            let file = files
                .iter_mut()
                .find(|f| f["path"] == *path)
                .ok_or_else(|| {
                    Failure::runtime("MISSING_OUTPUT", "Expected artifact was not written")
                })?;
            file["kind"] = json!(kind);
            if compact.len() < 2 {
                compact.push(json!({"kind":kind,"path":path}))
            }
        }
        if compact.is_empty() {
            return Err(Failure::runtime("MISSING_OUTPUT", "No artifacts produced"));
        }
        let manifest = json!({"interface_version":1,"tool":tool::NAME,"version":env!("CARGO_PKG_VERSION"),
            "operation":job.op,"request_id":job.id,"complete":true,"result":report.result,"passed":report.passed,
            "diagnostics":report.diagnostics,"artifacts":files});
        let mut out = fs::File::create_new(self.dir.join(MANIFEST))?;
        out.write_all(manifest.to_string().as_bytes())?;
        out.sync_all()?;
        drop(out);
        self.finish()?;
        compact.push(json!({"kind":"manifest","path":MANIFEST}));
        Ok(compact)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}
fn list(root: &Path, dir: &Path, files: &mut Vec<Value>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let path = entry.path();
        if ty.is_dir() {
            list(root, &path, files)?
        } else if ty.is_file() && entry.metadata()?.len() > 0 {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let kind = path.extension().and_then(|v| v.to_str()).unwrap_or("file");
            files.push(json!({"kind":kind,"path":name,"bytes":entry.metadata()?.len()}));
        } else {
            return Err(Failure::runtime(
                "INVALID_OUTPUT",
                "Empty file or unexpected link",
            ));
        }
    }
    Ok(())
}
