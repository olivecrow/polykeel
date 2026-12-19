//! Compact v1 tuples expand once into the same operations accepted by a full patch.
use crate::{Extensions, invalid, patch::*, scene::*, selector::*, wire};
use polykeel_core::{NodeId, PolykeelError, Revision};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::{Value, json};
use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
};

fn v1() -> u32 {
    1
}
fn is_v1(version: &u32) -> bool {
    *version == 1
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactPatchRequest {
    #[serde(
        default = "v1",
        skip_serializing_if = "is_v1",
        deserialize_with = "wire::version"
    )]
    pub schema_version: u32,
    #[serde(deserialize_with = "wire::id")]
    pub s: String,
    pub r: Revision,
    #[serde(deserialize_with = "wire::text")]
    pub id: String,
    #[serde(rename = "do", deserialize_with = "wire::min_items::<_, _, 1>")]
    pub ops: Vec<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CompactCheck>,
    #[serde(
        default,
        deserialize_with = "nested_capture",
        skip_serializing_if = "Option::is_none"
    )]
    pub see: Option<CompactCaptureRequest>,
    #[serde(default, skip_serializing_if = "ResponseMode::is_compact")]
    pub response_mode: ResponseMode,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactCaptureRequest {
    #[serde(
        default = "v1",
        skip_serializing_if = "is_v1",
        deserialize_with = "wire::version"
    )]
    pub schema_version: u32,
    #[serde(
        default,
        deserialize_with = "wire::opt_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub s: Option<String>,
    pub target: CaptureTarget,
    #[serde(alias = "dir")]
    pub direction: CaptureDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<CapturePreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<CaptureSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<CaptureStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolate: Option<bool>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub hide: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire_color: Option<WireColor>,
    #[serde(
        default,
        deserialize_with = "wire::opt_positive",
        skip_serializing_if = "Option::is_none"
    )]
    pub wire_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<ViewDistance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    #[serde(
        default,
        deserialize_with = "wire::opt_fov",
        skip_serializing_if = "Option::is_none"
    )]
    pub fov_deg: Option<f64>,
    #[serde(
        default,
        deserialize_with = "wire::opt_names",
        skip_serializing_if = "Option::is_none"
    )]
    pub refs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

fn nested_capture<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<CompactCaptureRequest>, D::Error> {
    let value = Value::deserialize(d)?;
    if value.get("s").is_some() || value.get("schema_version").is_some() {
        return Err(D::Error::custom(
            "scene and version belong on the outer request",
        ));
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(D::Error::custom)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CompactCheck {
    Scope(ValidationScope),
    Checks(#[serde(deserialize_with = "wire::required_names")] Vec<String>),
    Validate(ValidateRequest),
}

impl From<CompactCheck> for ValidateRequest {
    fn from(check: CompactCheck) -> Self {
        match check {
            CompactCheck::Validate(v) => v,
            CompactCheck::Scope(scope) => Self {
                scope,
                ..Self::default()
            },
            CompactCheck::Checks(checks) => Self {
                checks: Some(checks),
                ..Self::default()
            },
        }
    }
}

pub fn lower_compact_capture(
    input: impl Borrow<CompactCaptureRequest>,
) -> Result<InspectRequest, PolykeelError> {
    let c = input.borrow();
    if c.schema_version != 1 {
        return Err(invalid("expected capture schema_version 1"));
    }
    let inspect = InspectRequest {
        target: c.target.clone(),
        direction: Some(c.direction.clone()),
        preset: Some(c.preset.unwrap_or(CapturePreset::Quick384)),
        style: c.style,
        size: c.size.clone(),
        isolate: c.isolate,
        hide: c.hide.clone(),
        wire_color: c.wire_color.clone(),
        wire_width: c.wire_width,
        distance: c.distance.clone(),
        projection: c.projection,
        fov_deg: c.fov_deg,
        refs: c.refs.clone(),
        views: None,
        mode: None,
        overlay: None,
        compare: None,
        lock_camera: None,
        crease_mask_channel: None,
        space: None,
        ortho_height: None,
        padding: None,
        frame: None,
        wire_opacity: None,
        wire_scope: None,
        visibility: None,
        context_rings: None,
        compare_layer: None,
        msaa: None,
    };
    inspect.validate()?;
    Ok(inspect)
}

/// Expand without a loaded scene. Use lower_compact_patch_in_scene to reserve existing IDs.
pub fn lower_compact_patch(
    input: impl Borrow<CompactPatchRequest>,
) -> Result<PatchRequest, PolykeelError> {
    expand(input.borrow(), None)
}

pub fn lower_compact_patch_in_scene(
    input: impl Borrow<CompactPatchRequest>,
    scene: &SceneDocument,
) -> Result<PatchRequest, PolykeelError> {
    let patch = expand(input.borrow(), Some(scene))?;
    patch.validate_references(scene)?;
    Ok(patch)
}

fn expand(
    input: &CompactPatchRequest,
    scene: Option<&SceneDocument>,
) -> Result<PatchRequest, PolykeelError> {
    if input.schema_version != 1 || input.ops.is_empty() || input.id.is_empty() {
        return Err(invalid(
            "expected v1, an operation id and at least one tuple",
        ));
    }
    let mut reserved = BTreeMap::<String, BTreeSet<String>>::new();
    let mut created = BTreeSet::new();
    if let Some(scene) = scene {
        for (part, def) in &scene.parts {
            created.insert(part.to_string());
            reserved.insert(
                part.to_string(),
                def.active_modifiers()
                    .iter()
                    .map(|m| m.id().to_string())
                    .collect(),
            );
        }
    }
    let mut ops = Vec::new();
    for (i, tuple) in input.ops.iter().enumerate() {
        let error = |arg: usize, reason: &str| invalid(format!("/do/{i}/{arg}: {reason}"));
        let Some((Value::String(name), args)) = tuple.split_first() else {
            return Err(error(0, "expected a macro name"));
        };
        if let Some(arg) = args.iter().position(wire::has_null) {
            return Err(error(arg + 1, "unexpected null"));
        }
        let push = |ops: &mut Vec<PatchOp>, value: Value| -> Result<(), PolykeelError> {
            let op = serde_json::from_value(value)
                .map_err(|e| invalid(format!("/do/{i} ({name}): {e}")))?;
            ops.push(op);
            Ok(())
        };
        let mut insert =
            |part: &Value, kind: &str, mut params: Value| -> Result<(), PolykeelError> {
                let key = part
                    .as_str()
                    .ok_or_else(|| error(1, "expected a part id"))?;
                let used = reserved.entry(key.to_owned()).or_default();
                let mut n = 1;
                while used.contains(&format!("{kind}.{n}")) {
                    n += 1
                }
                let id = format!("{kind}.{n}");
                used.insert(id.clone());
                params["kind"] = json!(kind);
                params["id"] = json!(id);
                params["enabled"] = json!(true);
                push(
                    &mut ops,
                    json!({"op":"insert_modifier","part":part,"modifier":params}),
                )
            };
        match (name.as_str(), args) {
            ("box", [p, size]) => {
                let part = p.as_str().ok_or_else(|| error(1, "expected a part id"))?;
                let node = NodeId::new(format!("{part}.geometry"))?;
                if !created.insert(part.to_owned())
                    || scene.is_some_and(|s| s.nodes.contains_key(&node))
                {
                    return Err(error(1, "box part or node already exists"));
                }
                push(
                    &mut ops,
                    json!({"op":"replace_node","node":node,"value":{"op":"box","min":[0,0,0],"size":size}}),
                )?;
                push(
                    &mut ops,
                    json!({"op":"add_part","part":p,"value":{"geometry":node}}),
                )?;
            }
            ("move_to", [p, translation]) => push(
                &mut ops,
                json!({"op":"set_transform","part":p,"transform":{"translation":translation}}),
            )?,
            ("finish" | "bevel" | "round", [p, width, extra @ ..]) if extra.len() <= 1 => {
                if !width.as_f64().is_some_and(|x| x > 0.0) {
                    return Err(error(2, "expected positive width"));
                }
                let default = match name.as_str() {
                    "finish" => 2,
                    "round" => 4,
                    _ => 1,
                };
                let segments = extra.first().cloned().unwrap_or(json!(default));
                if name == "finish" {
                    insert(
                        p,
                        "edge_finish",
                        json!({"width":width,"segments":segments,"angle_deg":30,"weighted_normals":true}),
                    )?;
                } else {
                    let profile = if name == "bevel" { 0 } else { 1 };
                    insert(
                        p,
                        "edge_curve",
                        json!({"width":width,"segments":segments,"profile":profile}),
                    )?;
                }
            }
            ("sub", [p, preview, extra @ ..]) if extra.len() <= 1 => {
                insert(
                    p,
                    "subdivide",
                    json!({"preview_levels":preview,"final_levels":extra.first().unwrap_or(preview),"scheme":"catmull_clark","boundary":"preserve"}),
                )?;
            }
            ("soft_move", [target, translation, radius]) => {
                let edit: EditTarget =
                    serde_json::from_value(target.clone()).map_err(|e| error(1, &e.to_string()))?;
                let part = edit
                    .single_part(input.r)
                    .map_err(|e| error(1, &e.to_string()))?;
                if !radius.as_f64().is_some_and(|r| r > 0.0) {
                    return Err(error(3, "expected positive radius"));
                }
                insert(
                    &json!(part),
                    "soft_move",
                    json!({"target":target,"translation":translation,"space":"local","radius":radius,"falloff":radius,"distance_metric":"connected","curve":"smoothstep"}),
                )?;
            }
            ("weld", [p, distance, extra @ ..]) if extra.len() <= 1 => {
                let scope = extra.first().cloned().unwrap_or(json!("boundary"));
                insert(p, "weld", json!({"distance":distance,"scope":scope}))?;
            }
            ("texture", [material, slot, binding]) => {
                let texture = if binding.is_string() {
                    json!({"uri":binding})
                } else {
                    binding.clone()
                };
                push(
                    &mut ops,
                    json!({"op":"set_texture","material":material,"slot":slot,"texture":texture}),
                )?;
            }
            ("uv_project", [part, Value::Object(options)])
            | ("uv_transform", [part, _, Value::Object(options)]) => {
                if ["op", "part", "extensions"]
                    .iter()
                    .any(|k| options.contains_key(*k))
                {
                    return Err(error(args.len(), "unknown UV option"));
                }
                let mut op = Value::Object(options.clone());
                if name == "uv_transform" {
                    if options.get("channel").is_some_and(|c| c != &args[1]) {
                        return Err(error(3, "channel mismatch"));
                    }
                    op["channel"] = args[1].clone();
                }
                op["op"] = json!(name);
                op["part"] = part.clone();
                push(&mut ops, op)?;
            }
            ("uv_project", [p, c, method, extra @ ..]) if extra.len() <= 1 => {
                let tile = extra.first().cloned().unwrap_or(json!(1));
                push(
                    &mut ops,
                    json!({"op":"uv_project","part":p,"channel":c,"method":method,"tile_size":tile,"output":"authored"}),
                )?;
            }
            ("freeze", [p, through, id, extra @ ..]) if extra.len() <= 1 => {
                let profile = extra.first().cloned().unwrap_or(json!("final"));
                push(
                    &mut ops,
                    json!({"op":"freeze_modifiers","part":p,"through":through,"checkpoint_id":id,"profile":profile,"retain_recipe":true}),
                )?;
            }
            ("toggle", [p, m, enabled]) => push(
                &mut ops,
                json!({"op":"set_modifier_enabled","part":p,"modifier_id":m,"enabled":enabled}),
            )?,
            _ => return Err(error(0, "unknown macro or incorrect tuple arguments")),
        }
    }
    let patch = PatchRequest {
        schema_version: 1,
        scene_id: input.s.clone(),
        base_revision: input.r,
        operation_id: input.id.clone(),
        ops,
        validate: input.check.clone().map(Into::into),
        inspect: input.see.as_ref().map(lower_compact_capture).transpose()?,
        response_mode: input.response_mode,
        extensions: input.extensions.clone(),
    };
    patch.validate_syntax()?;
    Ok(patch)
}
