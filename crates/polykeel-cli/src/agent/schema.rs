//! The small set of request constraints below is shared by discovery and dispatch.
use super::{Failure, Result};
use serde_json::{Value, json};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";
pub fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
pub fn text() -> Value {
    json!({"type":"string","minLength":1})
}
pub fn count() -> Value {
    json!({"type":"integer","minimum":0})
}

pub struct Spec {
    pub inputs: Value,
    pub params: Value,
    pub result: Value,
    pub writes: &'static [&'static str],
    pub preview: bool,
    pub output_required: bool,
    /// Input dependencies published and enforced through the same schema.
    pub conditions: Vec<Value>,
}
impl Spec {
    pub fn request(&self) -> Value {
        let mut props = json!({
            "interface_version":{"type":"integer","const":1},
            "request_id":text(),"inputs":self.inputs,"params":self.params,
            "dry_run":{"type":"boolean","default":false}
        });
        let mut required = vec!["interface_version", "request_id", "inputs", "params"];
        if !self.preview {
            props["dry_run"]["const"] = json!(false)
        }
        if !self.writes.is_empty() {
            props["output_dir"] = text();
            if self.output_required {
                required.push("output_dir")
            }
        }
        let mut schema = object(props, &required);
        if self.preview {
            schema["anyOf"] = json!([{"required":["output_dir"]},
                {"required":["dry_run"],"properties":{"dry_run":{"const":true}}}]);
        }
        if !self.conditions.is_empty() {
            schema["allOf"] = json!(self.conditions);
        }
        schema["$schema"] = json!(DRAFT);
        schema
    }
    pub fn describe(&self) -> Value {
        let mut result = self.result.clone();
        result["$schema"] = json!(DRAFT);
        json!({"request_schema":self.request(),"result_schema":result,
            "effects":{"reads":self.inputs["properties"].as_object().unwrap().keys().collect::<Vec<_>>(),
            "writes":self.writes,"dry_run":self.preview,"replaces_files":false}})
    }
}

pub fn validate(v: &Value, rule: &Value, field: &str) -> Result<()> {
    let bad = |msg: &str| Failure::invalid("INVALID_REQUEST", msg).at(field);
    let kind = rule["type"].as_str().unwrap_or("");
    let ok = match kind {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        "boolean" => v.is_boolean(),
        "" => true,
        _ => false,
    };
    if !ok {
        return Err(bad(&format!("Expected {kind}")));
    }
    if rule.get("const").is_some_and(|x| v != x)
        || rule["enum"].as_array().is_some_and(|xs| !xs.contains(v))
    {
        return Err(bad("Unsupported value"));
    }
    if let Some(n) = v.as_f64()
        && (rule["minimum"].as_f64().is_some_and(|m| n < m)
            || rule["exclusiveMinimum"].as_f64().is_some_and(|m| n <= m)
            || rule["maximum"].as_f64().is_some_and(|m| n > m))
    {
        return Err(bad("Number outside the supported range"));
    }
    if let Some(s) = v.as_str() {
        let len = s.chars().count() as u64;
        if s.contains('\0')
            || rule["minLength"]
                .as_u64()
                .is_some_and(|n| len < n || s.trim().is_empty())
            || rule["maxLength"].as_u64().is_some_and(|n| len > n)
        {
            return Err(bad("Invalid string length or character"));
        }
    }
    if let Some(items) = v.as_array() {
        let len = items.len() as u64;
        if rule["minItems"].as_u64().is_some_and(|n| len < n)
            || rule["maxItems"].as_u64().is_some_and(|n| len > n)
        {
            return Err(bad("Invalid array length"));
        }
        for (i, item) in items.iter().enumerate() {
            if let Some(sub) = rule.get("items") {
                validate(item, sub, &format!("{field}[{i}]"))?
            }
        }
    }
    if let Some(props) = v.as_object() {
        let key = |k: &str| {
            if field.is_empty() {
                k.to_string()
            } else {
                format!("{field}.{k}")
            }
        };
        if let Some(required) = rule["required"].as_array() {
            for name in required.iter().filter_map(Value::as_str) {
                if !props.contains_key(name) {
                    return Err(
                        Failure::invalid("MISSING_FIELD", "Required field missing").at(key(name))
                    );
                }
            }
        }
        if let Some(rules) = rule["dependentRequired"].as_object() {
            for (trigger, requirements) in rules {
                if props.contains_key(trigger) {
                    for name in requirements
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                    {
                        if !props.contains_key(name) {
                            return Err(bad(&format!("{trigger} requires {name}")));
                        }
                    }
                }
            }
        }
        for (k, value) in props {
            if let Some(sub) = rule["properties"].get(k) {
                validate(value, sub, &key(k))?
            } else if rule["additionalProperties"] == false {
                return Err(Failure::invalid("UNKNOWN_FIELD", "Unrecognized field").at(key(k)));
            }
        }
    }
    if let Some(conditions) = rule["allOf"].as_array() {
        for clause in conditions {
            validate(v, clause, field)?;
        }
    }
    if let (Some(condition), Some(required)) = (rule.get("if"), rule.get("then"))
        && validate(v, condition, field).is_ok()
    {
        validate(v, required, field)?;
    }
    for (name, exact) in [("oneOf", true), ("anyOf", false)] {
        if let Some(options) = rule[name].as_array() {
            let matches = options
                .iter()
                .filter(|r| validate(v, r, field).is_ok())
                .count();
            if matches == 0 || (exact && matches != 1) {
                return Err(bad("Invalid combination of fields"));
            }
        }
    }
    Ok(())
}
