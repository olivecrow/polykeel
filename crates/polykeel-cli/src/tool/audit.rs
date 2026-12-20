use super::*;
use polykeel_engine::audit;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufWriter, Write},
};

// Stream unbounded part and finding lists from the audit without cloning them
// into the compact Keel result or a second JSON tree.
#[derive(serde::Serialize)]
struct FileReport<'a> {
    passed: bool,
    #[serde(flatten)]
    audit: &'a audit::Audit,
    checks_run: &'a Value,
    scene_diagnostics: &'a Value,
    file_checks: &'a [&'static str],
    skipped_checks: &'a BTreeMap<&'static str, &'static str>,
}

pub(super) fn check_file(
    session: &mut Session,
    job: &Job,
    path: &Path,
    stage: Option<&Path>,
) -> Result<Report> {
    let mut params = job.params.clone();
    let mut file_params = json!({});
    for key in ["require_uv", "allow_open", "budgets"] {
        if let Some(v) = params.as_object_mut().unwrap().remove(key) {
            file_params[key] = v;
        }
    }
    let options: audit::Options = serde_json::from_value(file_params)
        .map_err(|e| Failure::invalid("INVALID_REQUEST", e).at("params"))?;
    let mut skipped = BTreeMap::new();
    let mut report = Report::new(json!({"checks_run":[]}));
    let mut ran = BTreeSet::new();
    let mut full = json!({"checks_run":[],"diagnostics":[]});
    let world = if let Some(scene) = job.input("scene") {
        session
            .load_path(scene, false, None)
            .map_err(|e| engine(e).at("inputs.scene"))?;
        if !session.document().map_err(engine)?.checks.is_empty() || params.get("checks").is_some()
        {
            (report, full) = check_scene(session, &params)?;
            let declared = &session.document().map_err(engine)?.checks;
            for id in list(&full["checks_run"]).iter().filter_map(Value::as_str) {
                ran.insert(json!(declared[id])["kind"].as_str().unwrap().to_owned());
            }
        } else {
            session.build().map_err(engine)?;
            report.result["revision"] = json!(session.revision());
        }
        Some(session.world().map_err(engine)?)
    } else {
        None
    };
    for kind in ["clearance", "floor_gap", "exposed_coplanar"] {
        if !ran.contains(kind) {
            skipped.insert(
                kind,
                if world.is_none() {
                    "no scene"
                } else {
                    "no selected scene check"
                },
            );
        }
    }
    let mut checks = vec!["geometry", "topology", "normals", "uv", "materials"];
    if options.require_uv.is_empty() {
        skipped.insert("require_uv", "no channels requested");
    } else {
        checks.push("require_uv");
    }
    if options.budgets.is_empty() {
        skipped.insert("budgets", "no limits supplied");
    } else {
        checks.push("budgets");
    }
    check_cancel()?;
    let audit = audit::check_glb(path, &options, world)
        .map_err(|e| Failure::runtime("CHECK_INCOMPLETE", e).at("inputs.glb"))?;
    if !options.allow_open.is_empty() {
        let ids = audit.parts.iter().map(|p| &p.id).collect::<BTreeSet<_>>();
        if let Some(id) = options.allow_open.iter().find(|id| !ids.contains(id)) {
            return Err(
                Failure::invalid("UNKNOWN_PART", format!("No GLB placement '{id}'"))
                    .at("params.allow_open"),
            );
        }
    }
    for issue in &audit.findings {
        let mut entry = json!({"code":issue.code,"severity":"error","count":issue.count,
            "parts":issue.parts.iter().take(5).collect::<Vec<_>>()});
        if issue.parts.len() > 5 {
            entry["parts_total"] = json!(issue.parts.len());
        }
        if let Some(field) = &issue.field {
            entry["field"] = json!(field);
        }
        if let Some(actual) = issue.actual {
            entry["actual"] = json!(actual);
            entry["limit"] = json!(issue.limit);
        }
        report.diagnostics.push(entry);
    }
    let passed = report.passed != Some(false) && audit.findings.is_empty();
    report.passed = Some(passed);
    report.result["cost"] = json!(audit.cost);
    report.result["largest_parts"] = json!(&audit.parts[..5.min(audit.parts.len())]);
    report.result["largest_meshes"] = json!(&audit.meshes[..5.min(audit.meshes.len())]);
    report.result["file_checks"] = json!(checks);
    report.result["skipped_checks"] = json!(skipped);
    if let Some(dir) = stage {
        let mut file = BufWriter::new(File::create_new(dir.join("audit.json"))?);
        let details = FileReport {
            passed,
            audit: &audit,
            checks_run: &full["checks_run"],
            scene_diagnostics: &full["diagnostics"],
            file_checks: &checks,
            skipped_checks: &skipped,
        };
        serde_json::to_writer(&mut file, &details).map_err(|e| Failure::runtime("IO_ERROR", e))?;
        file.flush()?;
        file.get_ref().sync_all()?;
        report.files.push(("audit", "audit.json".into()));
    }
    Ok(report)
}

pub(super) fn check_asset(
    session: &mut Session,
    job: &Job,
    stage: Option<&Path>,
) -> Result<Report> {
    let options = job
        .params
        .get("review")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| Failure::invalid("INVALID_REQUEST", e).at("params.review"))?
        .unwrap_or_default();
    let mut result = session
        .check_asset(&options, false)
        .map_err(|e| engine(e).at("params.review"))?;
    let passed = result["passed"].as_bool();
    let findings = std::mem::take(&mut result["findings"]);
    result.as_object_mut().unwrap().remove("passed");
    result.as_object_mut().unwrap().remove("findings");
    let mut report = Report::new(result);
    report.passed = passed;
    if let Value::Array(items) = findings {
        report.diagnostics = items;
    }
    if let Some(dir) = stage {
        let full = session.check_asset(&options, true).map_err(engine)?;
        let mut file = BufWriter::new(File::create_new(dir.join("review.json"))?);
        serde_json::to_writer(&mut file, &full).map_err(|e| Failure::runtime("IO_ERROR", e))?;
        file.flush()?;
        file.get_ref().sync_all()?;
        report.files.push(("review", "review.json".into()));
    }
    Ok(report)
}
