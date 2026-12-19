use super::{engine, findings, native, summarize};
use crate::{
    agent::{Failure, Job, Report, Result, check_cancel, parse, regular_file},
    serve,
};
use polykeel_engine::Session;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn hash(scene: &Path) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(fs::read(scene)?)))
}
fn changed() -> Failure {
    Failure::invalid(
        "REVISION_CONFLICT",
        "Scene bytes changed. Read the current scene before editing.",
    )
    .at("params.scene_sha256")
}
pub fn guard(job: &Job, scene: &Path) -> Result<String> {
    let digest = hash(scene)?;
    if let Some(expected) = job.params["scene_sha256"].as_str() {
        if !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Failure::invalid("INVALID_DIGEST", "Expected 64 hex digits")
                .at("params.scene_sha256"));
        }
        if !digest.eq_ignore_ascii_case(expected) {
            return Err(changed());
        }
    }
    Ok(digest)
}

// The stage and the final directory are siblings. Relative paths stay valid after publication.
fn rebase(uri: &mut String, src: &Path, stage: &Path) -> Result<()> {
    if uri.starts_with("embedded:") {
        return Ok(());
    }
    let path = src.join(&*uri);
    regular_file(&path, "inputs.scene")?;
    if Path::new(uri).is_absolute() {
        return Ok(());
    }
    let absolute = path.canonicalize()?;
    let mut rel = PathBuf::new();
    for ancestor in stage.ancestors() {
        if let Ok(tail) = absolute.strip_prefix(ancestor) {
            *uri = rel.join(tail).to_string_lossy().replace('\\', "/");
            return Ok(());
        }
        rel.push("..");
    }
    *uri = absolute.to_string_lossy().into_owned();
    Ok(())
}
fn save(session: &Session, dir: &Path) -> Result<()> {
    let mut doc = session.document().map_err(engine)?.clone();
    let stage = dir.canonicalize()?;
    for res in doc.resources.values_mut() {
        rebase(&mut res.uri, session.base_dir(), &stage)?
    }
    for mat in doc.materials.values_mut() {
        for tex in mat.textures.values_mut() {
            if let Some(uri) = tex.uri.as_mut() {
                rebase(uri, session.base_dir(), &stage)?
            }
        }
    }
    let dest = dir.join("scene.json");
    let bytes =
        serde_json::to_vec_pretty(&doc).map_err(|e| Failure::runtime("INVALID_OUTPUT", e))?;
    fs::write(&dest, bytes)?;
    let mut verify = Session::new();
    verify.load_path(&dest, false, None).map_err(engine)?;
    verify.build().map_err(engine)?;
    verify.shutdown();
    Ok(())
}

pub fn apply(
    session: &mut Session,
    job: &Job,
    stage: Option<&Path>,
    digest: String,
) -> Result<Report> {
    let data = fs::read(job.input("patch").unwrap())?;
    let request = parse(&data, "inputs.patch")?;
    if request.get("base_review_revision").is_some() {
        return Err(Failure::invalid(
            "UNSUPPORTED_PATCH",
            "Use the native session for review patches",
        )
        .at("inputs.patch"));
    }
    let inspection = !request["inspect"].is_null() || !request["see"].is_null();
    let params = json!({"request":request,"dry_run":job.preview});
    // Native preview explicitly clears inspection and passes no artifact directory to the engine.
    let v = serve::execute(session, "patch", params, stage.unwrap_or(Path::new(".")))
        .map_err(native)?;
    // A session may retain an edit when its optional capture fails. A file job
    // has no external mutation yet and must never publish an incomplete set.
    if super::list(&v["diagnostics"])
        .iter()
        .any(|d| d["code"] == "INSPECT_FAILED")
    {
        return Err(Failure::runtime(
            "INSPECT_FAILED",
            "Patch capture failed. Check the renderer or omit inspection.",
        )
        .native("INSPECT_FAILED"));
    }
    let applied = v["applied"] == true;
    let accepted = if job.preview {
        v["would_apply"] == true
    } else {
        applied
    };
    let mut out = Report::new(json!({"revision":v["new_revision"],"applied":applied}));
    out.passed = Some(accepted);
    if v["extensions"].get("edits").is_some() {
        summarize(&v["extensions"], "edits", "edits_total", &mut out.result);
    }
    if let Some(counts) = v["extensions"].get("projection") {
        out.result["projection"] = counts.clone();
    }
    out.diagnostics = findings(&v);
    summarize(&v, "changed_parts", "changed_total", &mut out.result);
    if job.preview {
        out.result["would_apply"] = json!(accepted);
        out.result["scene_sha256"] = json!(digest);
        out.result["would_read"] = json!(["scene", "patch"]);
        out.result["would_write"] = if !accepted {
            json!([])
        } else if inspection {
            json!(["scene.json", "captures", "keel_result.json"])
        } else {
            json!(["scene.json", "keel_result.json"])
        };
    } else if applied {
        check_cancel()?;
        save(session, stage.unwrap())?;
        out.files.push(("scene", "scene.json".into()));
    }
    if hash(job.input("scene").unwrap())? != digest {
        return Err(changed());
    }
    Ok(out)
}
