//! Standalone help. Feature IDs only select embedded text, never filesystem paths.
use super::{Failure, Result};
use serde_json::{Value, json};

pub(super) const INDEX: &str = "docs/usage.md";

struct Guide {
    name: &'static str,
    doc: &'static str,
    markdown: &'static str,
}

impl Guide {
    fn entry(&self) -> Value {
        json!({
            "name": self.name,
            "doc": self.doc,
            "description": self.markdown.lines().nth(2).unwrap_or_default(),
            "available": true
        })
    }
}

macro_rules! guides {
    ($($id:literal),+ $(,)?) => {
        &[$(Guide {
            name: $id,
            doc: concat!("docs/features/", $id, ".md"),
            markdown: include_str!(concat!("../../../../docs/features/", $id, ".md")),
        }),+]
    };
}

const GUIDES: &[Guide] = guides![
    "describe",
    "file_jobs",
    "stdin",
    "build",
    "check",
    "patch",
    "patch_preview",
    "inspect",
    "compile",
    "check_asset",
    "face_visibility",
    "visibility_sampling",
    "automatic_visibility",
    "inspect_asset",
    "check_glb",
    "uv_handoff",
    "bake_handoff",
    "stdio",
    "load",
    "query",
    "status",
    "cancel",
    "close",
    "indexed_mesh",
    "subdivide_selected",
    "grow_faces",
    "bridge_loops",
    "bisect",
    "loop_cut",
    "cleanup",
    "loft_preserve_samples",
    "curve_deform",
    "project_vertices",
    "bend",
    "taper",
    "twist",
    "sample_path",
    "scatter_surface",
    "legacy_snapshot",
    "soft_move",
    "geodesic",
    "smooth_subdivision",
    "look_at",
    "asset_isolation",
    "penetration",
    "lod_deviation",
    "metadata",
    "height_stamp",
    "transfer_surface",
    "python",
    "subdivide",
    "fair",
    "smooth_shading",
    "edge_finish",
    "sweep",
    "lathe",
    "poly_build",
    "instances",
    "nested_prefabs",
    "override",
    "list_overrides",
    "apply_override",
    "revert_override",
    "unpack",
    "unpack_all",
    "edit_group",
    "make_unique",
    "create_variant",
    "relations",
];

pub(super) fn describe(mut reply: Value, name: Option<&str>) -> Result<Value> {
    reply["release_tag"] = json!(option_env!("KEEL_RELEASE_TAG"));
    reply["index"] = json!(INDEX);
    if let Some(id) = name {
        let guide = GUIDES
            .iter()
            .find(|guide| guide.name == id)
            .ok_or_else(|| {
                Failure::invalid("UNKNOWN_FEATURE", "See describe --features --json").at("feature")
            })?;
        reply["feature"] = guide.entry();
        reply["markdown"] = json!(guide.markdown);
    } else {
        reply["features"] = Value::Array(GUIDES.iter().map(Guide::entry).collect());
    }
    Ok(reply)
}
