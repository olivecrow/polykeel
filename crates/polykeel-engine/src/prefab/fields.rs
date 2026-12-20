//! Author only the changed fields. A path enters another file only via a reference,
//! never by interpreting arbitrary user input as a filename or JSON pointer.
use super::*;

pub(super) fn split(target: &str) -> Result<(&str, &str)> {
    let (id, tail) = target.split_once('/').unwrap_or((target, ""));
    SceneInstanceId::new(id)?;
    if target.ends_with('/') || target.split('/').count() > 66 {
        return Err(invalid("invalid placement path"));
    }
    Ok((id, tail))
}

pub(super) fn reference<'a>(doc: &'a SceneDocument, id: &str) -> Result<&'a SceneReferenceDef> {
    doc.references
        .get(&SceneInstanceId::new(id)?)
        .ok_or_else(|| invalid(format!("missing reference {id}")))
}

pub(super) fn matches(path: &str, scope: &str) -> bool {
    path == scope || path.strip_prefix(scope).is_some_and(|v| v.starts_with('/'))
}

pub(super) fn put(r: &mut SceneReferenceDef, item: PrefabOverride) {
    if let Some(existing) = r
        .overrides
        .iter_mut()
        .find(|v| v.target == item.target && v.field == item.field)
    {
        *existing = item;
    } else {
        r.overrides.push(item);
    }
}

fn property<T: Serialize + serde::de::DeserializeOwned>(
    record: &mut T,
    field: &str,
    value: Option<&Value>,
) -> Result<Value> {
    let mut object = serde_json::to_value(&*record).map_err(invalid)?;
    let (container, key) = match field {
        "translation" | "rotation_xyzw" | "scale" => (&mut object["transform"], field),
        _ => (&mut object, field),
    };
    let before = container[key].clone();
    if let Some(new) = value {
        container[key] = new.clone();
        *record = serde_json::from_value(object).map_err(|e| invalid(format!("{field}: {e}")))?;
    }
    Ok(before)
}

fn placement(field: &str) -> bool {
    matches!(field, "translation" | "rotation_xyzw" | "scale" | "tags")
}

// Resolve an immediate part, part/instance pair, or nested link. The caller
// supplies the active variant so changes land in the stack actually being used.
pub(super) fn local(
    doc: &mut SceneDocument,
    target: &str,
    field: &str,
    value: Option<&Value>,
    variant: Option<Variant>,
) -> Result<Value> {
    let (id, tail) = split(target)?;
    let bad = || invalid(format!("unsupported override {target}.{field}"));
    if let Some(r) = doc.references.get_mut(&SceneInstanceId::new(id)?) {
        if !tail.is_empty()
            || !(placement(field) || matches!(field, "active_layers" | "variant" | "detail_tier"))
        {
            return Err(bad());
        }
        return property(r, field, value);
    }
    let part_id = PartId::new(id)?;
    if !tail.is_empty() {
        let i = doc
            .instances
            .get_mut(&InstanceId::new(tail)?)
            .filter(|i| i.part == part_id)
            .ok_or_else(|| invalid(format!("missing instance {target}")))?;
        if !(placement(field) || field == "material") {
            return Err(bad());
        }
        let inherited = property(i, field, value)?;
        return if inherited.is_null() {
            property(
                doc.parts
                    .get_mut(&part_id)
                    .ok_or_else(|| invalid("missing part"))?,
                field,
                None,
            )
        } else {
            Ok(inherited)
        };
    }
    let part = doc
        .parts
        .get_mut(&part_id)
        .ok_or_else(|| invalid(format!("missing override target {id}")))?;
    if placement(field) || matches!(field, "detail_tier" | "variant") {
        if field == "variant" && variant.is_some() {
            return Err(invalid("reference already selects a variant"));
        }
        return property(part, field, value);
    }
    let active = variant.or(part.variant).unwrap_or(Variant::Default);
    let replacement = part.variants.get_mut(&active);
    if let Some(key) = field.strip_prefix("node.") {
        let geometry = replacement
            .as_ref()
            .and_then(|v| v.geometry.as_ref())
            .unwrap_or(&part.geometry);
        let node = doc
            .nodes
            .get(geometry)
            .ok_or_else(|| invalid("missing geometry"))?;
        let mut raw = serde_json::to_value(node).map_err(invalid)?;
        let previous = raw
            .get(key)
            .filter(|_| key != "op")
            .ok_or_else(bad)?
            .clone();
        if let Some(new) = value {
            raw[key] = new.clone();
            let node: NodeOp = serde_json::from_value(raw).map_err(invalid)?;

            // Isolate the selected part even when it shares a node with a sibling.
            let private = NodeId::new(format!("_prefab.{id}.{}", name(active)))?;
            if doc.nodes.contains_key(&private) && geometry != &private {
                return Err(invalid(format!("reserved node collision {private}")));
            }
            doc.nodes.insert(private.clone(), node);
            if let Some(v) = replacement {
                v.geometry = Some(private)
            } else {
                part.geometry = private
            }
        }
        return Ok(previous);
    }
    if let Some(key) = field.strip_prefix("modifier.") {
        let (id, param) = key.rsplit_once('.').ok_or_else(bad)?;
        if matches!(param, "id" | "kind" | "extensions") {
            return Err(bad());
        }
        let stack = if let Some(v) = replacement {
            v.modifiers.get_or_insert_with(|| part.modifiers.clone())
        } else {
            &mut part.modifiers
        };
        let m = stack
            .iter_mut()
            .find(|m| m.id().as_str() == id)
            .ok_or_else(|| invalid(format!("missing modifier {id}")))?;
        let mut raw = serde_json::to_value(&*m).map_err(invalid)?;
        let before = raw.get(param).ok_or_else(bad)?.clone();
        if let Some(v) = value {
            raw[param] = v.clone();
            *m = serde_json::from_value(raw).map_err(invalid)?;
        }
        return Ok(before);
    }
    if !matches!(
        field,
        "material" | "geometry" | "material_overrides" | "modifiers" | "uv_attachments"
    ) {
        return Err(bad());
    }
    if let Some(v) = replacement {
        let old = property(v, field, value)?;
        if !old.is_null() {
            return Ok(old);
        }
        return property(part, field, None);
    }
    property(part, field, value)
}

// Each evaluation consumes one path segment. An outer layer wins over an
// inherited override, without modifying either source document.
pub(crate) fn overlay(
    doc: &mut SceneDocument,
    item: &PrefabOverride,
    variant: Option<Variant>,
) -> Result<()> {
    let (id, tail) = split(&item.target)?;
    if !tail.is_empty()
        && let Some(r) = doc.references.get_mut(&SceneInstanceId::new(id)?)
    {
        let mut child = item.clone();
        child.target = tail.into();
        if let Some(local) = &mut r.local {
            return overlay(local, &child, r.variant);
        }
        put(r, child);
    } else {
        local(doc, &item.target, &item.field, Some(&item.value), variant)?;
    }
    Ok(())
}

pub(super) fn source_field(
    inputs: &eval::Inputs,
    doc: &SceneDocument,
    base: &Path,
    r: &SceneReferenceDef,
    target: &str,
    field: &str,
) -> Result<Value> {
    let (mut source, dir) = load(inputs, doc, base, r)?;
    let (id, tail) = split(target)?;
    if !tail.is_empty()
        && let Some(nested) = source.references.get(&SceneInstanceId::new(id)?)
    {
        if let Some(inner) = nested
            .overrides
            .iter()
            .find(|o| o.target == tail && o.field == field)
        {
            return Ok(inner.value.clone());
        }
        return source_field(inputs, &source, &dir, nested, tail, field);
    }
    local(&mut source, target, field, None, r.variant)
}

pub(super) fn record(
    inputs: &eval::Inputs,
    doc: &mut SceneDocument,
    base: &Path,
    target: &str,
    field: &str,
    value: &Value,
) -> Result<()> {
    let (head, tail) = split(target)?;
    let r = reference(doc, head)?;
    if tail.is_empty() {
        return Err(invalid(
            "specify a child path such as building/door. Use set_reference for the root pose",
        ));
    }
    let before = source_field(inputs, doc, base, r, tail, field)?;
    let item = PrefabOverride {
        target: tail.into(),
        field: field.into(),
        value: value.clone(),
        base_hash: Some(digest(&before)?),
    };
    let r = doc
        .references
        .get_mut(&SceneInstanceId::new(head)?)
        .unwrap();
    put(r, item);
    Ok(())
}
