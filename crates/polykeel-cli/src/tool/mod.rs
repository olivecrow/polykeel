//! Compact views of the same engine operations used by the native CLI and session.
mod audit;
mod patch;
mod schema;

use crate::{
    agent::{Failure, Job, Report, Result, check_cancel},
    serve,
};
use polykeel_engine::Session;
pub use schema::{describe, spec};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

/// Bump together with the SDK when its required command contract changes.
/// Release builds can have the same Cargo version across development revisions.
pub const SDK_REVISION: u32 = 2;
pub const NAME: &str = "polykeel";
pub const OPS: &[&str] = &["build", "check", "patch", "inspect", "compile"];

fn native(err: crate::Error) -> Failure {
    let code = err
        .data
        .as_ref()
        .and_then(|d| d.get("code"))
        .cloned()
        .unwrap_or(json!(err.code));
    let kind = code.as_str().unwrap_or("");
    let failure = match (err.code, kind) {
        (-32800, _) => Failure::runtime("CANCELLED", err.message),
        (-32603, _) => Failure::runtime("IO_ERROR", err.message),
        (_, "INSPECT_FAILED" | "RESOURCE_BUDGET_EXCEEDED" | "CSG_BACKEND_FAILURE") => {
            Failure::runtime(kind, err.message)
        }
        (
            _,
            "REVISION_CONFLICT"
            | "OPERATION_ID_CONFLICT"
            | "CAGE_TOPOLOGY_MISMATCH"
            | "UV_REBIND_REQUIRED"
            | "SELECTOR_GUARD_FAILED"
            | "UV_MAPPING_AMBIGUOUS"
            | "ATTACHMENT_UNRESOLVED",
        ) => Failure::invalid(kind, err.message),
        (-32602, _) => Failure::invalid("INVALID_REQUEST", err.message),
        _ => Failure::invalid("INVALID_INPUT", err.message),
    };
    failure.native(code)
}
fn engine(e: polykeel_core::PolykeelError) -> Failure {
    native(e.into())
}

pub fn execute(job: &Job, stage: Option<&Path>) -> Result<Report> {
    let mut session = Session::new();
    let result = operate(&mut session, job, stage);
    session.shutdown();
    result
}
fn operate(session: &mut Session, job: &Job, stage: Option<&Path>) -> Result<Report> {
    use polykeel_engine::asset::Input;
    use serde::Deserialize;
    let asset = if let Some(source) = &job.inline_asset {
        Some(
            Input::deserialize(source)
                .map_err(|e| Failure::invalid("INVALID_REQUEST", e).at("inputs.asset"))?,
        )
    } else {
        job.input("asset").map(|p| Input::File(p.to_owned()))
    };
    if let Some(asset) = asset {
        if job.op == "inspect" {
            let stage =
                stage.ok_or_else(|| Failure::invalid("MISSING_FIELD", "output_dir is required"))?;
            let preview = job
                .params
                .get("preview")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| Failure::invalid("INVALID_REQUEST", e).at("params.preview"))?
                .unwrap_or_default();
            session
                .load_for_inspection(asset, &preview)
                .map_err(|e| engine(e).at("inputs.asset"))?;
            check_cancel()?;
            let out = session
                .inspect_asset(preview, &job.base_dir, &stage.join("views"))
                .map_err(engine)?;
            let mut report = Report::new(
                json!({"images":out.paths.len(),"captures":"views/captures.json",
                "adapter":out.adapter,"backend":out.backend,"warnings":out.warnings}),
            );
            report.files.push(("cameras", "views/captures.json".into()));
            for path in out.paths {
                report
                    .files
                    .push(("inspect", relative(stage, &json!(path))?));
            }
            return Ok(report);
        }
        session
            .load_asset(asset, false, None)
            .map_err(|e| engine(e).at("inputs.asset"))?;
        check_cancel()?;
        return audit::check_asset(session, job, stage);
    }
    if let Some(path) = job.input("glb") {
        return audit::check_file(session, job, path, stage);
    }
    let scene = job.input("scene").unwrap();
    let digest = if job.op == "patch" {
        Some(patch::guard(job, scene)?)
    } else {
        None
    };
    if job.op == "compile" && job.params["legacy_snapshot"] == true {
        session.load_legacy_path(scene, false, None)
    } else {
        session.load_path(scene, false, None)
    }
    .map_err(|e| engine(e).at("inputs.scene"))?;
    check_cancel()?;
    match job.op.as_str() {
        "build" if job.params.get("list_overrides").is_some() => {
            let mut params = job.params["list_overrides"].clone();
            params["kind"] = json!("list_overrides");
            Ok(Report::new(
                serve::execute(session, "query", params, Path::new(".")).map_err(native)?,
            ))
        }
        "build" => {
            let v = serve::execute(session, "build", json!({}), Path::new(".")).map_err(native)?;
            let mut result = json!({"revision":v["revision"],"parts":session.world().map_err(engine)?.parts.len(),
                "vertices":v["total_vertices"],"triangles":v["total_triangles"]});
            if v.get("edits").is_some() {
                summarize(&v, "edits", "edits_total", &mut result);
            }
            if let Some(counts) = v.get("projection") {
                result["projection"] = counts.clone();
            }
            Ok(Report::new(result))
        }
        "check" => check_scene(session, &job.params).map(|(report, _)| report),
        "patch" => patch::apply(session, job, stage, digest.unwrap()),
        "inspect" => inspect(session, job, stage.unwrap()),
        "compile" => compile(session, job, stage.unwrap()),
        _ => unreachable!(),
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn summarize(v: &Value, name: &str, total: &str, out: &mut Value) {
    let ids = list(&v[name]);
    out[name] = json!(&ids[..8.min(ids.len())]);
    if ids.len() > 8 {
        out[total] = json!(ids.len())
    }
}
fn findings(v: &Value) -> Vec<Value> {
    let mut groups = BTreeMap::new();
    for d in list(&v["diagnostics"]) {
        let severity = match d["severity"].as_str() {
            Some("fatal" | "error") => "error",
            Some("warning") => "warning",
            _ => "info",
        };
        let key = (
            severity,
            d["code"].to_string(),
            d["parts"].to_string(),
            d["check_id"].to_string(),
        );
        let (item, count) = groups.entry(key).or_insert_with(|| {
            let mut diag = json!({"code":d["code"],"severity":severity});
            if let Some(check) = d["check_id"].as_str() {
                diag["check"] = json!(check)
            }
            // Keep the first measured witness when grouping like scene findings.
            if d["measurement"]["depth_m"].is_number()
                || d["measurement"]["silhouette_delta"].is_object()
            {
                diag["measurement"] = d["measurement"].clone();
                diag["threshold"] = d["threshold"].clone();
            }
            summarize(d, "parts", "parts_total", &mut diag);
            (diag, 0usize)
        });
        *count += 1;
        if *count > 1 {
            item["count"] = json!(*count)
        }
    }
    groups.into_values().map(|(d, _)| d).collect()
}
fn check_scene(session: &mut Session, p: &Value) -> Result<(Report, Value)> {
    let declared = &session.document().map_err(engine)?.checks;
    let ids = list(&p["checks"]);
    if ids
        .iter()
        .any(|id| !declared.contains_key(id.as_str().unwrap()))
    {
        return Err(
            Failure::invalid("UNKNOWN_CHECK", "Choose check IDs declared in this scene")
                .at("params.checks"),
        );
    }
    let expected = if ids.is_empty() {
        declared.len()
    } else {
        ids.len()
    };
    let mut req = p.clone();
    req["scope"] = json!("all");
    let v = serve::execute(session, "check", req, Path::new(".")).map_err(native)?;
    let ran = list(&v["checks_run"]);
    if expected == 0
        || ran.len() != expected
        || (!ids.is_empty() && ids != ran)
        || !v["passed"].is_boolean()
    {
        return Err(Failure::runtime(
            "CHECK_INCOMPLETE",
            "No checks declared or one or more checks did not finish",
        ));
    }
    let mut report = Report::new(json!({"revision":v["revision"]}));
    summarize(&v, "checks_run", "checks_total", &mut report.result);
    if p["scope"] == "affected" {
        report.result["effective_scope"] = json!("all")
    }
    report.passed = Some(
        v["passed"] == true
            && !list(&v["diagnostics"])
                .iter()
                .any(|d| list(&p["reject_on"]).contains(&d["severity"])),
    );
    report.diagnostics = findings(&v);
    Ok((report, v))
}
fn relative(stage: &Path, v: &Value) -> Result<String> {
    let path = Path::new(v.as_str().unwrap_or_default());
    let name = path
        .strip_prefix(stage)
        .map_err(|_| Failure::runtime("INVALID_OUTPUT", "Artifact outside job directory"))?;
    Ok(name.to_string_lossy().replace('\\', "/"))
}
fn inspect(session: &mut Session, job: &Job, stage: &Path) -> Result<Report> {
    let mut req = job.params.clone();
    if req.get("direction").is_none() {
        req["direction"] = json!("iso_fr")
    }
    if req.get("preset").is_none() {
        req["preset"] = json!("quick384")
    }
    if req["mode"] == "crease_mask" {
        req["crease_mask_channel"] = json!("crease")
    }
    let v = serve::execute(session, "inspect", req, stage).map_err(native)?;
    let paths = list(&v["paths"])
        .iter()
        .map(|path| relative(stage, path))
        .collect::<Result<Vec<_>>>()?;
    let result = json!({"target":job.params["target"],"width_px":v["width"],"height_px":v["height"],"images":paths.len(),
        "captures":"captures.json","paths":paths,"cameras":v["cameras"],"samples":v["samples"],"backend":v["backend"],"adapter":v["adapter"],"warnings":v["warnings"]});
    std::fs::write(stage.join("captures.json"), result.to_string())?;
    let mut report = Report::new(result);
    for path in paths {
        report.files.push(("image", path));
    }
    report.files.push(("cameras", "captures.json".into()));
    Ok(report)
}
fn compile(session: &mut Session, job: &Job, stage: &Path) -> Result<Report> {
    let mut req = job.params.clone();
    req.as_object_mut().unwrap().remove("legacy_snapshot");
    req["output_dir"] = json!(stage);
    let v = serve::execute(session, "compile", req, stage).map_err(native)?;
    let mut report =
        Report::new(json!({"revision":v["revision"],"loss_count":list(&v["losses"]).len()}));
    for (kind, key) in [("geometry", "geometry_path"), ("build", "build_path")] {
        report.files.push((kind, relative(stage, &v[key])?))
    }
    let mut names = Vec::new();
    for item in list(&v["uv_handoff"]) {
        let name = format!(
            "uv/{}/uv_handoff_export.json",
            item["part_id"].as_str().unwrap()
        );
        report.files.push(("uv_handoff", name.clone()));
        names.push(name);
    }
    if !names.is_empty() {
        if names.len() > 4 {
            report.result["uv_count"] = json!(names.len());
            names.truncate(4)
        }
        report.result["uv_manifests"] = json!(names);
    }
    if !v["bake_handoff"].is_null() {
        let name = "bake/bake_handoff.json";
        report.files.push(("bake_handoff", name.into()));
        report.result["bake_manifest"] = json!(name);
    }
    Ok(report)
}
