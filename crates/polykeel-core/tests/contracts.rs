use polykeel_core::*;
use serde_json::{Value, from_value, json, to_value};

#[test]
fn ids_cannot_bypass_the_pattern() {
    for s in ["A", "_", "a.b-2_D", "_1"] {
        let id: NodeId = s.parse().unwrap();
        assert_eq!(id.as_str(), s);
        assert_eq!(to_value(&id).unwrap(), json!(s));
        assert_eq!(id.to_string(), s);
    }
    for s in ["", "0", "-a", ".a", "ab/c", "한", "z ", "a\n", "a:b"] {
        assert!(PartId::new(s).is_err());
        assert!(from_value::<PartId>(json!(s)).is_err());
    }
    assert_eq!(to_value(Revision(u64::MAX)).unwrap(), json!(u64::MAX));
    assert!(from_value::<ReviewRevision>(json!(-1)).is_err());
}

#[test]
fn hashes_match_blake3_and_ignore_the_sign_of_zero() {
    for (len, expected) in [
        (
            0,
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        (
            1025,
            "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444",
        ),
        (
            4097,
            "9b4052b38f1c5fc8b1f9ff7ac7b27cd242487b3d890d15c96a1c25b8aa0fb995",
        ),
        (
            100_000,
            "d93c23eedaf165a7e0be908ba86f1a7a520d568d2d13cde787c8580c5c72cc54",
        ),
    ] {
        let data = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let hash = ContentHash::from_bytes(&data);
        assert_eq!(hash.to_string(), format!("blake3:{expected}"));
        let mut streamed = blake3::Hasher::new();
        for group in data.chunks(8) {
            streamed.update(group);
        }
        assert_eq!(hash.0, *streamed.finalize().as_bytes());
        assert_eq!(
            from_value::<ContentHash>(to_value(hash).unwrap()).unwrap(),
            hash
        );
    }
    for invalid in [
        "blake3:01".to_owned(),
        "0".repeat(64),
        format!("blake3:{}", "A".repeat(64)),
    ] {
        assert!(invalid.parse::<ContentHash>().is_err());
    }
    let mut hasher = blake3::Hasher::new();
    hash_f64_canonical(&mut hasher, -0.).unwrap();
    assert_eq!(hasher.finalize(), blake3::hash(&0f64.to_le_bytes()));
    assert!(hash_f64_canonical(&mut hasher, f64::NAN).is_err());
}

#[test]
fn diagnostic_schema_round_trip() {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/v1/diagnostic.schema.json")).unwrap();
    let codes = schema["$defs"]["Code"]["enum"].as_array().unwrap();
    let patch: Value =
        serde_json::from_str(include_str!("../../../schemas/v1/patch.schema.json")).unwrap();
    assert_eq!(patch["$defs"]["Code"], schema["$defs"]["Code"]);
    assert_eq!(codes.len(), 36);
    assert!(codes.contains(&json!("PROVENANCE_INCOMPLETE")));
    assert!(codes.contains(&json!("SELECTOR_GUARD_FAILED")));
    let unique: std::collections::BTreeSet<_> = codes.iter().map(Value::as_str).collect();
    assert_eq!(unique.len(), codes.len());
    for code in codes {
        let parsed: DiagnosticCode = from_value(code.clone()).unwrap();
        assert_eq!(to_value(parsed).unwrap(), *code);
    }
    assert!(from_value::<DiagnosticCode>(json!("UNKNOWN")).is_err());
    for level in schema["$defs"]["Severity"]["enum"].as_array().unwrap() {
        assert_eq!(
            to_value(from_value::<Severity>(level.clone()).unwrap()).unwrap(),
            *level
        );
    }
    let sample = json!({"code":"NON_MANIFOLD","severity":"warning","parts":["wall"],
        "features":["opening"],"measurement":{"count":3},"threshold":2,
        "witness":{"point":[1.0,0.0,0.0]},"bounds":null,"method":"incidence",
        "source_nodes":["extrude"],"suggested_actions":[],"confidence":1.0,"revision":3});
    let d: Diagnostic = from_value(sample.clone()).unwrap();
    assert_eq!(to_value(&d).unwrap(), sample);
}

#[test]
fn coordinate_round_trip_and_bounds() {
    let t = Transform3 {
        translation: DVec3::X,
        rotation: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
        scale: DVec3::new(1., 2., 3.),
    };
    let matrix = t.matrix().unwrap();
    let p = matrix.transform_point3(DVec3::Z);
    assert!(p.abs_diff_eq(4. * DVec3::X, 1e-12));
    assert!(
        matrix
            .inverse()
            .transform_point3(p)
            .abs_diff_eq(DVec3::Z, 1e-12)
    );
    assert!(
        Transform3 {
            scale: DVec3::ZERO,
            ..t
        }
        .matrix()
        .is_err()
    );
    assert!(
        Transform3 {
            translation: DVec3::NAN,
            ..t
        }
        .matrix()
        .is_err()
    );
    assert!(Aabb3::from_points(&[]).is_none());
    let bounds = Aabb3::from_points(&[DVec3::ZERO, DVec3::new(3., 4., 0.)]).unwrap();
    assert_eq!(bounds.diagonal(), 5.);
    assert_eq!(Tolerance::default().at(5.), 1e-6);
    assert_eq!(Tolerance::default().at(1e6), 1e-3);
    assert_eq!(ComputePolicy::default(), ComputePolicy::CpuOnly);
}

#[test]
fn cancellation_reaches_clones() {
    let token = CancelToken::new();
    let worker = token.clone();
    worker.check().unwrap();
    std::thread::spawn(move || worker.cancel()).join().unwrap();
    assert!(matches!(token.check(), Err(PolykeelError::Cancelled)));
    assert!(!CancelToken::new().is_cancelled());
}
