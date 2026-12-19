use crate::{Error, Result};
use serde_json::{Value, json};

const TOOLS: [(&str, &str, &[&str]); 9] = [
    (
        "describe",
        "List supported operations, styles and presets",
        &[],
    ),
    (
        "load",
        "Load a scene from path or inline JSON",
        &["path", "inline", "base_dir", "replace", "base_revision"],
    ),
    (
        "query",
        "Query parts, bounds, selectors or reference_images",
        &["kind", "part", "target", "selector", "revision"],
    ),
    (
        "patch",
        "Apply a scene, compact or review patch",
        &["request", "expand", "dry_run", "artifact_dir"],
    ),
    (
        "check",
        "Validate the current scene",
        &["scope", "checks", "reject_on", "revision"],
    ),
    (
        "inspect",
        "Capture PNGs for a target and view",
        &[
            "target",
            "direction",
            "preset",
            "style",
            "mode",
            "size",
            "out_dir",
            "refs",
            "isolate",
            "hide",
            "revision",
        ],
    ),
    (
        "compile",
        "Export geometry, sidecars and optional handoffs",
        &[
            "out_dir",
            "base_name",
            "format",
            "preset",
            "pivot",
            "embed_textures",
            "uv_handoff",
            "bake_handoff",
            "revision",
        ],
    ),
    ("status", "Read current revisions and resource usage", &[]),
    ("close", "Close the scene or the session", &["scope"]),
];

pub fn initialize(params: &Value) -> Value {
    let version = params["protocolVersion"]
        .as_str()
        .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18"))
        .unwrap_or("2025-11-25");
    json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},
        "serverInfo":{"name":"polykeel","version":env!("CARGO_PKG_VERSION")}})
}
pub fn list() -> Value {
    let tools: Vec<_> = TOOLS
        .iter()
        .map(|(name, description, keys)| {
            let mut props = json!({});
            for &k in *keys {
                props[k] = match k {
                    "request" | "inline" | "selector" => json!({"type":"object"}),
                    "revision" | "base_revision" => json!({"type":"integer","minimum":0}),
                    "dry_run" | "expand" | "isolate" | "replace" | "embed_textures" => {
                        json!({"type":"boolean"})
                    }
                    "checks" | "refs" | "hide" | "reject_on" | "uv_handoff" | "bake_handoff" => {
                        json!({"type":"array"})
                    }
                    "target" | "direction" | "size" | "pivot" => json!({}),
                    "scope" if *name == "close" => {
                        json!({"type":"string","enum":["scene","session"]})
                    }
                    _ => json!({"type":"string"}),
                };
            }
            json!({"name":name,"description":description,
            "inputSchema":{"type":"object","properties":props},"outputSchema":{"type":"object"}})
        })
        .collect();
    json!({"tools":tools})
}

pub fn call(mut params: Value) -> Result<(String, Value)> {
    let name = params["name"]
        .as_str()
        .ok_or_else(|| Error::params("missing tool name"))?
        .to_owned();
    if !TOOLS.iter().any(|(n, _, _)| *n == name) {
        return Err(Error::params("unknown tool"));
    }
    let args = params
        .as_object_mut()
        .unwrap()
        .remove("arguments")
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err(Error::params("expected an arguments object"));
    }
    Ok((name, args))
}

pub fn result(result: Result<Value>) -> Value {
    let (body, failed) = match result {
        Ok(v) => {
            let rejected = v["applied"] == false && v["dry_run"] != true;
            (v, rejected)
        }
        Err(e) => (json!({"error":e}), true),
    };
    json!({"structuredContent":body, "content":[{"type":"text","text":body.to_string()}],"isError":failed})
}
