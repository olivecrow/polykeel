//! Session operations shared by one-shot commands and the stdio protocol.
use crate::{Error, Result};
use polykeel_core::{DiagnosticCode, PolykeelError, Revision};
use polykeel_engine::{CompileRequest, Session};
use polykeel_ir::{
    CompactCaptureRequest, CompactPatchRequest, InspectRequest, PatchRequest, ReviewPatchOp,
    ReviewPatchRequest, SceneDocument, lower_compact_capture,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const METHODS: [&str; 13] = [
    "describe",
    "load",
    "build",
    "query",
    "patch",
    "check",
    "inspect",
    "compile",
    "status",
    "cancel",
    "close",
    "sample_path",
    "scatter_surface",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Load {
    #[serde(default)]
    legacy_snapshot: bool,
    asset: Option<polykeel_engine::asset::Input>,
    preview: Option<polykeel_engine::asset::Preview>,
    out_dir: Option<PathBuf>,
    mesh: Option<polykeel_engine::IndexedInput>,
    path: Option<PathBuf>,
    inline: Option<Value>,
    base_dir: Option<PathBuf>,
    #[serde(default)]
    replace: bool,
    base_revision: Option<Revision>,
}

fn take<T: DeserializeOwned>(v: &mut Value, key: &str) -> Result<Option<T>> {
    Ok(v.as_object_mut()
        .and_then(|o| o.remove(key))
        .map(serde_json::from_value)
        .transpose()?)
}

fn body(mut params: Value) -> Result<Value> {
    if let Some(request) = take(&mut params, "request")? {
        empty(&params)?;
        Ok(request)
    } else {
        Ok(params)
    }
}
fn empty(v: &Value) -> Result<()> {
    if v.as_object().is_some_and(|o| o.is_empty()) {
        Ok(())
    } else {
        Err(Error::params("unexpected parameters"))
    }
}
fn conflict(message: &str) -> Error {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::RevisionConflict,
        message: message.into(),
    }
    .into()
}

fn invalid_params(err: PolykeelError) -> Error {
    let mut rpc = Error::from(err);
    rpc.code = -32602;
    with_data(rpc)
}

fn with_data(mut err: Error) -> Error {
    // Keep the original diagnostic code and retry hints when available.
    if err.data.is_none() {
        err.data = Some(json!({"code": err.code, "message": err.message}));
    }
    err
}

pub fn negotiate(params: &Value, first: bool) -> Result<()> {
    let Some(versions) = params.get("protocol_versions") else {
        if first {
            return Err(Error::params("protocol_versions required"));
        }
        return empty(params);
    };
    if params.as_object().is_none_or(|o| o.len() != 1)
        || !versions
            .as_array()
            .is_some_and(|v| v.contains(&json!(1)) && v.iter().all(Value::is_u64))
    {
        return Err(Error::params("expected protocol_versions containing 1"));
    }
    Ok(())
}

pub fn execute(session: &mut Session, method: &str, p: Value, dir: &Path) -> Result<Value> {
    dispatch(session, method, p, dir).map_err(|err| {
        if err.code == -32000 {
            with_data(err)
        } else {
            err
        }
    })
}

fn dispatch(session: &mut Session, method: &str, mut p: Value, dir: &Path) -> Result<Value> {
    if !p.is_object() {
        return Err(Error::params("expected an object"));
    }
    if matches!(
        method,
        "build" | "check" | "inspect" | "compile" | "scatter_surface"
    ) && take::<Revision>(&mut p, "revision")?.is_some_and(|v| v != session.revision())
    {
        return Err(conflict("stale scene revision"));
    }
    Ok(match method {
        "describe" => {
            negotiate(&p, false)?;
            let mut result = json!(session.describe());
            result["protocol_version"] = json!(1);
            result["sdk_revision"] = json!(crate::tool::SDK_REVISION);
            result["tool"] = json!(crate::tool::NAME);
            result["macros"] = json!({
                "box":"part size","move_to":"part translation","finish":"part width [segments=2]",
                "bevel":"part width [segments=1]","round":"part width [segments=4]",
                "sub":"part preview [final=preview]","soft_move":"target translation radius",
                "weld":"part distance [scope=boundary]","texture":"material albedo binding",
                "toggle":"part modifier enabled",
                "freeze":"part through checkpoint_id [profile=final]"
            });
            result
        }
        "load" => {
            let Load {
                legacy_snapshot,
                asset,
                preview,
                out_dir,
                mesh,
                path,
                inline,
                base_dir,
                replace,
                base_revision,
            } = serde_json::from_value(p)?;
            if legacy_snapshot && path.is_none() {
                return Err(Error::params("legacy_snapshot requires path"));
            }
            if (preview.is_some() || out_dir.is_some())
                && (asset.is_none() || preview.is_none() || out_dir.is_none())
            {
                return Err(Error::params(
                    "load preview requires asset, preview and out_dir",
                ));
            }
            if let Some(asset) = asset {
                if mesh.is_some() || path.is_some() || inline.is_some() || base_dir.is_some() {
                    return Err(Error::params("asset must be the only source"));
                }
                if let (Some(preview), Some(out)) = (preview, out_dir) {
                    let base = std::env::current_dir().map_err(|e| Error::params(e.to_string()))?;
                    let (loaded, captures) = session.inspect_source(
                        asset,
                        replace,
                        base_revision,
                        preview,
                        &base,
                        &out,
                    )?;
                    let mut response = json!(loaded);
                    response["captures"] = json!(captures);
                    return Ok(response);
                }
                return Ok(json!(session.load_asset(asset, replace, base_revision)?));
            }
            if let Some(input) = mesh {
                if path.is_some() || inline.is_some() || base_dir.is_some() {
                    return Err(Error::params("mesh cannot be combined with a scene source"));
                }
                return Ok(json!(session.load_indexed(
                    input,
                    replace,
                    base_revision
                )?));
            }
            let loaded = match (path, inline) {
                (Some(path), None) if base_dir.is_none() => {
                    if legacy_snapshot {
                        session.load_legacy_path(&path, replace, base_revision)?
                    } else {
                        session.load_path(&path, replace, base_revision)?
                    }
                }
                (None, Some(doc)) => {
                    let doc =
                        SceneDocument::parse_json(&doc.to_string()).map_err(invalid_params)?;
                    session.load_inline(doc, base_dir, replace, base_revision)?
                }
                _ => {
                    return Err(Error::params(
                        "supply path or inline with optional base_dir",
                    ));
                }
            };
            json!(loaded)
        }
        "build" => {
            empty(&p)?;
            let mut result = json!(session.build()?);
            result["revision"] = json!(session.revision());
            result
        }
        "query" if session.has_asset() => {
            if take::<String>(&mut p, "kind")?.as_deref() != Some("asset_faces") {
                return Err(Error::params(
                    "use query(kind=asset_faces,faces=[...]) for an asset",
                ));
            }
            let ids = take::<Vec<usize>>(&mut p, "faces")?
                .ok_or_else(|| Error::params("missing faces"))?;
            empty(&p)?;
            json!({"revision":session.revision(),"faces":session.asset_faces(&ids)?})
        }
        "query" if p["kind"] == "list_overrides" => {
            p.as_object_mut().unwrap().remove("kind");
            let target = take::<String>(&mut p, "target")?;
            let offset = take::<usize>(&mut p, "offset")?.unwrap_or_default();
            let limit = take::<usize>(&mut p, "limit")?.unwrap_or(8);
            empty(&p)?;
            session.list_overrides(target.as_deref(), offset, limit)?
        }
        "query" => json!(session.query(serde_json::from_value(p)?)?),
        "scatter_surface" => json!(
            session
                .scatter_surface(serde_json::from_value(p)?)
                .map_err(invalid_params)?
        ),
        "sample_path" => json!(
            session
                .sample_path(serde_json::from_value(p)?)
                .map_err(invalid_params)?
        ),
        "check" if session.has_asset() => {
            let details = take::<bool>(&mut p, "details")?.unwrap_or(false);
            let options =
                take::<polykeel_engine::asset::Options>(&mut p, "review")?.unwrap_or_default();
            empty(&p)?;
            session.check_asset(&options, details)?
        }
        "check" => json!(session.check(serde_json::from_value(p)?)?),
        "patch" => patch(session, p, dir)?,
        "inspect" if session.has_asset() => {
            let preview =
                take::<polykeel_engine::asset::Preview>(&mut p, "preview")?.unwrap_or_default();
            let out = take::<PathBuf>(&mut p, "out_dir")?
                .ok_or_else(|| Error::params("out_dir is required"))?;
            empty(&p)?;
            let base = std::env::current_dir().map_err(|e| Error::params(e.to_string()))?;
            json!(session.inspect_asset(preview, &base, &out)?)
        }
        "inspect" => {
            let out = take::<PathBuf>(&mut p, "out_dir")?;
            let request = body(p)?;
            let req = if ["s", "dir", "schema_version", "extensions"]
                .iter()
                .any(|k| request.get(k).is_some())
            {
                let c: CompactCaptureRequest = serde_json::from_value(request)?;
                if let Some(id) = &c.s
                    && session.status().scene_id.as_ref() != Some(id)
                {
                    return Err(Error::params("capture scene_id mismatch"));
                }
                lower_compact_capture(c).map_err(invalid_params)?
            } else {
                InspectRequest::from_value(request).map_err(invalid_params)?
            };
            json!(session.inspect(req, out.as_deref().unwrap_or(dir))?)
        }
        "compile" => {
            if let Some(out) = take::<Value>(&mut p, "out_dir")? {
                if p.get("output_dir").is_some() {
                    return Err(Error::params("duplicate output directory"));
                }
                p["output_dir"] = out;
            }
            if p.get("output_dir").is_none() {
                return Err(Error::params("out_dir is required"));
            }
            if p["format"] == "scene" {
                let out = take::<PathBuf>(&mut p, "output_dir")?.unwrap();
                p.as_object_mut().unwrap().remove("format");
                if take::<Revision>(&mut p, "revision")?.is_some_and(|r| r != session.revision()) {
                    return Err(conflict("stale scene revision"));
                }
                empty(&p)?;
                session.document()?;
                let files = super::agent::save_scene(session, &out)?;
                return Ok(
                    json!({"revision":session.revision(),"scene":out.join("scene.json"),"files":files}),
                );
            }
            if p["format"] == "buffers" {
                let out = take::<PathBuf>(&mut p, "output_dir")?
                    .ok_or_else(|| Error::params("out_dir is required"))?;
                p.as_object_mut().unwrap().remove("format");
                empty(&p)?;
                return Ok(json!(session.save_indexed(&out)?));
            }
            let req: CompileRequest = serde_json::from_value(p)?;
            json!(session.compile(req)?)
        }
        "status" => {
            empty(&p)?;
            json!(session.status())
        }
        "close" => {
            let scope =
                take::<String>(&mut p, "scope")?.ok_or_else(|| Error::params("missing scope"))?;
            empty(&p)?;
            match scope.as_str() {
                "scene" => session.close_scene(),
                "session" => (), // The supervisor flushes before stopping the worker.
                _ => return Err(Error::params("expected scene or session")),
            }
            json!({"closed":true,"scope":scope})
        }
        _ => return Err(Error::new(-32601, "method not found")),
    })
}

fn patch(session: &mut Session, mut p: Value, dir: &Path) -> Result<Value> {
    let expand = take::<bool>(&mut p, "expand")?.unwrap_or(false);
    let dry = take::<bool>(&mut p, "dry_run")?.unwrap_or(false);
    let out = take::<PathBuf>(&mut p, "artifact_dir")?;
    let dir = Some(out.as_deref().unwrap_or(dir));
    let request = body(p)?;
    if request.get("base_review_revision").is_some() {
        let mut req =
            ReviewPatchRequest::parse_json(&request.to_string()).map_err(invalid_params)?;
        if !dry && !expand {
            return Ok(json!(session.review_patch(req)?));
        }
        if req.scene_id != session.document()?.scene_id {
            return Err(Error::params("review scene_id mismatch"));
        }
        if req.base_review_revision != session.review_revision() {
            return Err(conflict("stale review revision"));
        }
        if expand && !dry {
            return Ok(json!(req));
        }
        let mut scratch = preview(session)?;
        // Replay the current images as a single transaction in the private scene.
        let images = &session.review_state().unwrap().reference_images;
        if !images.is_empty() {
            let mut seed = req.clone();
            seed.operation_id.push_str(".seed");
            seed.base_review_revision = scratch.review_revision();
            seed.ops = images
                .iter()
                .map(|image| ReviewPatchOp::AddReferenceImage {
                    image: Box::new(image.clone()),
                    extensions: Default::default(),
                })
                .collect();
            scratch.review_patch(seed)?;
        }
        let expanded = expand.then(|| json!(req));
        req.base_review_revision = scratch.review_revision();
        let mut result = json!(scratch.review_patch(req)?);
        result["base_review_revision"] = json!(session.review_revision());
        result["new_review_revision"] = json!(session.review_revision());
        result["would_apply"] = json!(true);
        result["applied"] = json!(false);
        result["dry_run"] = json!(true);
        if let Some(req) = expanded {
            result["expanded"] = req;
        }
        return Ok(result);
    }

    let mut req = if request.get("do").is_some() {
        let compact: CompactPatchRequest = serde_json::from_value(request)?;
        if !expand && !dry {
            return Ok(json!(session.patch_compact(compact, dir)?));
        }
        session.expand_compact(&compact)?
    } else {
        PatchRequest::from_value(request).map_err(invalid_params)?
    };
    if !expand && !dry {
        return Ok(json!(session.patch(req, dir)?));
    }
    if req.base_revision != session.revision() {
        return Err(conflict("stale patch revision"));
    }
    if session.is_indexed() {
        let report = session.preview_indexed(&req)?;
        if !dry {
            return Ok(json!(req));
        }
        let mut result = json!(report);
        result["new_revision"] = json!(session.revision());
        result["applied"] = json!(false);
        result["would_apply"] = json!(true);
        result["dry_run"] = json!(true);
        if expand {
            result["expanded"] = json!(req);
        }
        return Ok(result);
    }
    req.validate_references(session.document()?)?;
    if !dry {
        return Ok(json!(req));
    }

    let expanded = expand.then(|| json!(req));
    let mut scratch = preview(session)?;
    req.base_revision = scratch.revision();
    req.inspect = None;
    let mut report = scratch.patch(req, None)?;
    let would_apply = report.applied;
    report.applied = false;
    report.base_revision = session.revision();
    report.new_revision = session.revision();
    for d in &mut report.diagnostics {
        d.revision = session.revision();
    }
    let mut result = json!(report);
    result["would_apply"] = json!(would_apply);
    result["dry_run"] = json!(true);
    if let Some(req) = expanded {
        result["expanded"] = req;
    }
    Ok(result)
}

fn preview(session: &Session) -> Result<Session> {
    Ok(session.preview_session()?)
}
