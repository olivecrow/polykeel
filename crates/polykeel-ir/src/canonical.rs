//! Deterministic v1 content keys. The JSON tree holds typed scalars, not source tokens.
use crate::{PatchRequest, SceneDocument};
use polykeel_core::ContentHash;
use serde_json::{Map, Value, json};

impl SceneDocument {
    /// Hash the declared scene. Resource reads and session state belong to the caller.
    pub fn canonical_hash(&self) -> ContentHash {
        hash(
            "scene",
            serde_json::to_value(self).expect("scene has string map keys"),
        )
    }
}

impl PatchRequest {
    pub fn canonical_hash(&self) -> ContentHash {
        let mut request = serde_json::to_value(self).expect("patch has string map keys");
        request.as_object_mut().unwrap().remove("response_mode");
        hash("patch", request)
    }
}

fn hash(domain: &str, mut value: Value) -> ContentHash {
    normalize(&mut value);
    let mut bytes = Vec::new();
    encode(
        &Value::Array(vec![domain.into(), 1.into(), value]),
        &mut bytes,
    );
    ContentHash::from_bytes(&bytes)
}

fn default_field(map: &mut Map<String, Value>, key: &str, value: Value) {
    map.entry(key).or_insert(value);
}

fn defaults(map: &mut Map<String, Value>) {
    match map.get("op").and_then(Value::as_str) {
        Some("plane") => default_field(map, "normal", json!([0., 0., 1.])),
        Some("extrude") => default_field(map, "direction", json!([0., 0., 1.])),
        Some("lathe") => default_field(map, "axis", json!([0., 1., 0.])),
        Some("disk") => default_field(map, "center", json!([0., 0., 0.])),
        Some("sweep") => default_field(map, "miter_limit", json!(4.0)),
        Some("mirror") => default_field(map, "merge", json!(false)),
        Some("checkpoint") => default_field(map, "retain_recipe", json!(true)),
        _ => {}
    }
    if map.contains_key("kind") && map.contains_key("enabled") && map.contains_key("id") {
        default_field(map, "strength", json!(1.0));
        default_field(map, "binding", json!("semantic"));
    }
    if map.contains_key("shape") && map.contains_key("falloff") {
        default_field(map, "distance_metric", json!("euclidean"));
        default_field(map, "invert", json!(false));
    }
    if map.get("kind").is_some_and(|v| v == "between") {
        default_field(map, "t", json!(0.5))
    }
    if map.contains_key("target")
        && (map.contains_key("direction") || map.contains_key("views"))
        && !map.contains_key("op")
        && !map.contains_key("kind")
    {
        default_field(map, "preset", json!("quick384"));
    }
}

fn normalize(value: &mut Value) {
    if let Value::Array(items) = value {
        for item in items {
            normalize(item)
        }
        return;
    }
    let Some(map) = value.as_object_mut() else {
        return;
    };
    defaults(map);
    for (key, v) in map {
        match key.as_str() {
            // These keys contain user-defined names, never field names.
            "extensions" | "parameters" => real_numbers(v),
            "nodes" | "parts" | "anchors" | "instances" | "materials" | "relations" | "checks"
            | "cameras" | "layers" | "references" | "variants" | "resources" | "textures"
                if v.is_object() =>
            {
                for item in v.as_object_mut().unwrap().values_mut() {
                    if key == "materials"
                        && let Some(material) = item.as_object_mut()
                    {
                        default_field(material, "preview_tile_size", json!(1.0));
                    }
                    normalize(item);
                }
            }
            "tags" | "preserve" => sort_strings(v),
            "tags_by_role" => {
                if let Some(tags) = v.as_object_mut() {
                    for t in tags.values_mut() {
                        sort_strings(t)
                    }
                }
            }
            "face_tags" => {
                if let Some(tags) = v.as_array_mut() {
                    for t in tags {
                        sort_strings(t)
                    }
                }
            }
            "rotation_xyzw" | "frame" if v.is_array() => normalize_vector(v, true),
            "axis" | "normal" | "direction" | "up_hint" | "up" if v.is_array() => {
                normalize_vector(v, false)
            }
            name if name.ends_with("_deg") => radians(v),
            _ => normalize(v),
        }
    }
}

fn sort_strings(value: &mut Value) {
    if let Some(items) = value.as_array_mut() {
        items.sort_unstable_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
}

fn real_numbers(value: &mut Value) {
    match value {
        Value::Number(n) => *value = Value::from(n.as_f64().unwrap()),
        Value::Object(o) => o.values_mut().for_each(real_numbers),
        Value::Array(a) => a.iter_mut().for_each(real_numbers),
        _ => {}
    }
}
fn radians(value: &mut Value) {
    if let Some(x) = value.as_f64() {
        *value = Value::from(x.to_radians())
    } else if let Some(a) = value.as_array_mut() {
        a.iter_mut().for_each(radians)
    }
}

fn normalize_vector(value: &mut Value, quaternion: bool) {
    let Some(a) = value.as_array_mut() else {
        return;
    };
    let max = a
        .iter()
        .filter_map(Value::as_f64)
        .map(f64::abs)
        .fold(0., f64::max);
    if max == 0. {
        return;
    }
    let length = a
        .iter()
        .filter_map(Value::as_f64)
        .map(|x| (x / max).powi(2))
        .sum::<f64>()
        .sqrt();
    let negate = quaternion
        && [3, 0, 1, 2]
            .iter()
            .filter_map(|&i| a.get(i)?.as_f64())
            .find(|&n| n != 0.)
            .is_some_and(|n| n < 0.);
    for x in a {
        if let Some(n) = x.as_f64() {
            *x = Value::from((n / max) / if negate { -length } else { length });
        }
    }
}

fn put_len(bytes: &mut Vec<u8>, n: usize) {
    bytes.extend((n as u64).to_le_bytes())
}
fn string(key: &str, bytes: &mut Vec<u8>) {
    bytes.push(5);
    put_len(bytes, key.len());
    bytes.extend_from_slice(key.as_bytes());
}

fn encode(v: &Value, bytes: &mut Vec<u8>) {
    match v {
        Value::Null => bytes.push(0),
        Value::Bool(b) => bytes.push(if *b { 2 } else { 1 }),
        Value::Number(n) => {
            if let Some(i) = n.as_u64() {
                bytes.push(3);
                bytes.extend(i.to_le_bytes());
            } else {
                bytes.push(4);
                let f = n.as_f64().unwrap();
                bytes.extend(if f == 0.0 { 0.0 } else { f }.to_le_bytes());
            }
        }
        Value::String(s) => string(s, bytes),
        Value::Array(a) => {
            bytes.push(6);
            put_len(bytes, a.len());
            for item in a {
                encode(item, bytes)
            }
        }
        Value::Object(o) => {
            bytes.push(7);
            put_len(bytes, o.len());
            // Keep the same order even if another crate enables serde_json/preserve_order.
            let mut pairs: Vec<_> = o.iter().collect();
            pairs.sort_unstable_by_key(|(key, _)| *key);
            for (k, item) in pairs {
                string(k, bytes);
                encode(item, bytes)
            }
        }
    }
}
