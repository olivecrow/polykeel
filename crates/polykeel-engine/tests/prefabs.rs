use polykeel_engine::{PatchRequest, Session};
use serde_json::{Value, json};

fn op(pk: &mut Session, ops: Value) -> polykeel_engine::Result<polykeel_engine::PatchResult> {
    let request: PatchRequest = serde_json::from_value(json!({
        "schema_version":1,"scene_id":"test","base_revision":pk.revision(),
        "operation_id":format!("step{}",pk.revision().0),"ops":ops
    }))
    .unwrap();
    pk.patch(request, None)
}

fn scene() -> Session {
    let mut s = Session::new();
    let root = std::env::current_dir().unwrap();
    s.register_reference(
        root.join("virtual.json"),
        include_str!("../../../examples/nested-prefabs/modules/pillar.json"),
    );
    let doc=serde_json::from_value(json!({
        "schema_version":1,"scene_id":"test","nodes":{},"parts":{},
        "resources":{"a":{"kind":"scene","uri":"virtual.json"}},
        "references":{"left":{"resource":"a"},"right":{"resource":"a","transform":{"translation":[4,0,0]}}}
    })).unwrap();
    s.load_inline(doc, Some(root), false, None).unwrap();
    s
}

#[test]
fn overrides_share_geometry_and_are_revision_safe() {
    let mut pk = scene();
    assert_eq!(pk.build().unwrap().recomputed_geometry, 1);
    let report = op(
        &mut pk,
        json!([{"op":"override","target":"right/shaft","field":"translation","value":[0,1,0]}]),
    )
    .unwrap();
    assert_eq!(report.recomputed_geometry, 0);
    let world = pk.world().unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &world.parts["left/shaft"].mesh,
        &world.parts["right/shaft"].mesh
    ));
    assert_eq!(pk.list_overrides(None, 0, 8).unwrap()["total"], 1);
    let revision = pk.revision();
    let promote = json!({"op":"apply_override","target":"right/shaft","to":"right"});
    assert!(
        op(
            &mut pk,
            json!([promote,{"op":"override","target":"left/missing","field":"tags","value":["x"]}])
        )
        .is_err()
    );
    assert_eq!(pk.revision(), revision);
    assert!(!pk.has_source_edits());
    let report = op(&mut pk, json!([promote])).unwrap();
    assert_eq!(report.extensions["prefab"][0]["placements"], 2);
    assert_eq!(pk.list_overrides(None, 0, 8).unwrap()["total"], 0);
    let original = pk.document().unwrap().clone();
    op(&mut pk, json!([{"op":"unpack_all","target":"left"}])).unwrap();
    let y = pk.world().unwrap().bounds.unwrap().max.y;
    assert_eq!(y, 4.);
    pk.load_inline(original, None, true, Some(pk.revision()))
        .unwrap();
    pk.build().unwrap();
    assert_eq!(pk.world().unwrap().bounds.unwrap().max.y, 3.);
}

#[test]
fn shared_links_keep_one_copy_in_the_source_and_isolate_shape_changes() {
    let mut pk = scene();
    pk.build().unwrap();
    op(
        &mut pk,
        json!([{"op":"override","target":"left/shaft","field":"node.size","value":[1,7,1]}]),
    )
    .unwrap();
    let world = pk.world().unwrap();
    assert_ne!(
        world.parts["left/shaft"].geometry_hash,
        world.parts["right/shaft"].geometry_hash
    );
    assert_eq!(pk.build().unwrap().recomputed_geometry, 0);
    let serialized = serde_json::to_value(pk.document().unwrap()).unwrap();
    assert_eq!(serialized["nodes"], json!({}));
    assert_eq!(
        serialized["references"]["left"]["overrides"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    op(&mut pk, json!([{"op":"revert_override","target":"left"}])).unwrap();
    let world = pk.world().unwrap();
    assert_eq!(
        world.parts["left/shaft"].geometry_hash,
        world.parts["right/shaft"].geometry_hash
    );
}
