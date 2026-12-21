use super::{engine, findings, native, summarize};
use crate::{
    agent::{Failure, Job, Report, Result, check_cancel, parse},
    serve,
};
use polykeel_engine::Session;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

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

pub fn apply(
    session: &mut Session,
    job: &Job,
    stage: Option<&Path>,
    digest: String,
) -> Result<Report> {
    let request = if let Some(p) = job.input("patch") {
        parse(&fs::read(p)?, "inputs.patch")?
    } else {
        json!({"schema_version":1,"scene_id":session.document().map_err(engine)?.scene_id,
        "operation_id":job.id,"base_revision":session.revision(),"ops":job.params["ops"]})
    };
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
    if v["extensions"].get("prefab").is_some() {
        summarize(&v["extensions"], "prefab", "prefab_total", &mut out.result);
        summarize(
            &v["extensions"],
            "invalidated_parts",
            "invalidated_total",
            &mut out.result,
        );
        for key in ["prefab_total", "invalidated_total"] {
            if let Some(n) = v["extensions"].get(key) {
                out.result[key] = n.clone();
            }
        }
        out.result["recomputed_geometry"] = v["recomputed_geometry"].clone();
    }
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
        out.result["would_read"] = if job.input("patch").is_some() {
            json!(["scene", "patch"])
        } else {
            json!(["scene"])
        };
        out.result["would_write"] = if !accepted {
            json!([])
        } else if inspection {
            json!(["scene.json", "captures", "keel_result.json"])
        } else {
            json!(["scene.json", "keel_result.json"])
        };
        if accepted && let Some(events) = v["extensions"]["prefab"].as_array() {
            out.result["would_read"]
                .as_array_mut()
                .unwrap()
                .push(json!("linked scenes"));
            if v["extensions"]["source_edits"] == true
                || events
                    .iter()
                    .any(|event| event.get("to").is_some() || event.get("resource").is_some())
            {
                out.result["would_write"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("source_*.json"));
            }
        }
    } else if applied {
        check_cancel()?;
        for file in session.write_scene_bundle(stage.unwrap()).map_err(engine)? {
            out.files.push((
                if file == "scene.json" {
                    "scene"
                } else {
                    "source"
                },
                file,
            ));
        }
    }
    if hash(job.input("scene").unwrap())? != digest {
        return Err(changed());
    }
    Ok(out)
}
