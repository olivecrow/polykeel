//! Exercise the shipped process, including exit status, stdout framing and the filesystem.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

const EXE: &str = env!("CARGO_BIN_EXE_polykeel");
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Temp {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("polykeel v1 작업 {}-{label}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, value: &Value) {
        fs::write(self.0.join(name), value.to_string()).unwrap();
    }
    fn call(&self, args: &[&str], input: &str, code: i32) -> Value {
        let mut child = Command::new(EXE)
            .current_dir(&self.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let r = child.wait_with_output().unwrap();
        let s = String::from_utf8(r.stdout).unwrap();
        assert_eq!(
            r.status.code(),
            Some(code),
            "{args:?} {s} {}",
            String::from_utf8_lossy(&r.stderr)
        );
        assert!(s.ends_with('\n') && s.lines().count() == 1, "{s}");
        let mut v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["interface_version"], 1);
        assert_eq!(v["tool"], "polykeel");
        if v.get("ok").is_some() {
            assert_eq!(v["ok"], matches!(code, 0 | 3));
            assert_eq!(v.get("error").is_some(), matches!(code, 1 | 2));
            if code == 3 {
                assert_eq!(v["passed"], false)
            }
            if matches!(code, 1 | 2) {
                assert!(v["passed"].is_null() && v["error"]["retryable"].is_boolean())
            }
        }
        v.as_object_mut().unwrap().remove("elapsed_ms");
        v
    }
    fn run(&self, op: &str, job: &Value, code: i32) -> Value {
        let v = self.call(&[op, "--request", "-", "--json"], &job.to_string(), code);
        assert_eq!(v["request_id"], job["request_id"]);
        v
    }
}
fn job(inputs: Value) -> Value {
    json!({"interface_version":1,"request_id":"test-1","inputs":inputs,"params":{}})
}

#[test]
fn discovery_and_errors_are_self_contained() {
    let d = Temp::new("contract");
    let desc = d.call(&["describe", "--json"], "", 0);
    assert_eq!(desc["release_tag"], json!(option_env!("KEEL_RELEASE_TAG")));
    for op in OPS {
        assert!(desc["operations"].as_array().unwrap().contains(&json!(op)));
        let v = d.call(&["describe", op, "--schema", "--json"], "", 0);
        assert_eq!(v["operation"], *op);
        for key in ["request_schema", "result_schema"] {
            assert_eq!(
                v[key]["$schema"],
                "https://json-schema.org/draft/2020-12/schema"
            )
        }
    }
    let args = ["check", "--request", "-", "--json"];
    for body in [
        "{",
        r#"{"request_id":"one","request_id":"two"}"#,
        r#"{"params":{"a":1,"a":2}}"#,
        "{} {}",
    ] {
        assert_eq!(d.call(&args, body, 2)["error"]["code"], "INVALID_JSON");
    }
    let mut j = job(json!({"scene":"missing.json"}));
    assert_eq!(
        d.run("unknown", &j, 2)["error"]["code"],
        "UNKNOWN_OPERATION"
    );
    assert_eq!(d.run("check", &j, 2)["error"]["code"], "INPUT_NOT_FOUND");
    j["interface_version"] = json!(99);
    assert_eq!(
        d.run("check", &j, 2)["error"]["code"],
        "UNSUPPORTED_VERSION"
    );
    j["interface_version"] = json!(1);
    j["params"]["typo"] = json!(true);
    assert_eq!(d.run("check", &j, 2)["error"]["field"], "params.typo");
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
}

const OPS: &[&str] = &["build", "check", "patch", "inspect", "compile"];
fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(path)
}
fn load(path: &str) -> Value {
    serde_json::from_slice(&fs::read(fixture(path)).unwrap()).unwrap()
}
#[test]
fn compact_read_only_jobs_and_empty_checks() {
    let d = Temp::new("read");
    let lamp = fixture("desk-lamp/scene.json");
    let j = job(json!({"scene":lamp}));
    d.write("job.json", &j);
    let v = d.run("check", &j, 0);
    assert_eq!(v["passed"], true);
    assert_eq!(v["result"]["checks_run"], json!(["topology"]));
    assert!(v.to_string().len() < 400);
    assert_eq!(
        v,
        d.call(&["check", "--request", "job.json", "--json"], "", 0)
    );
    let v = d.run("build", &j, 0);
    assert_eq!(v["result"]["vertices"], 9136);
    assert_eq!(v["result"]["triangles"], 18308);
    assert_eq!(v["result"]["parts"], 3);
    let mut scene = load("desk-lamp/scene.json");
    scene["checks"] = json!({});
    d.write("empty.json", &scene);
    let v = d.run("check", &job(json!({"scene":"empty.json"})), 1);
    assert_eq!(v["error"]["code"], "CHECK_INCOMPLETE");
    assert_eq!(
        d.call(
            &["inspect", "file.json", "--request", "job.json", "--json"],
            "",
            2
        )["error"]["code"],
        "INVALID_ARGUMENTS"
    );
}

#[test]
fn guarded_edits_and_failed_checks() {
    let d = Temp::new("patch");
    let original = fs::read(fixture("windowed-wall/scene.json")).unwrap();
    fs::write(d.0.join("scene.json"), &original).unwrap();
    let v = d.run("check", &job(json!({"scene":"scene.json"})), 3);
    assert_eq!(v["diagnostics"][0]["code"], "SWEEP_BLOCKED");
    let mut patch = load("windowed-wall/patch-move-post.json");
    patch.as_object_mut().unwrap().remove("inspect");
    d.write("patch.json", &patch);
    let mut j = job(json!({"scene":"scene.json","patch":"patch.json"}));
    j["dry_run"] = json!(true);
    let v = d.run("patch", &j, 0);
    assert_eq!(v["result"]["would_apply"], true);
    assert_eq!(v["result"]["applied"], false);
    assert_eq!(v["result"]["would_read"], json!(["scene", "patch"]));
    assert_eq!(
        v["result"]["would_write"],
        json!(["scene.json", "keel_result.json"])
    );
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
    j["params"]["scene_sha256"] = v["result"]["scene_sha256"].clone();
    j["dry_run"] = json!(false);
    j["output_dir"] = json!("fixed");
    assert_eq!(d.run("patch", &j, 0)["result"]["applied"], true);
    d.run("check", &job(json!({"scene":"fixed/scene.json"})), 0);
    assert_eq!(d.run("patch", &j, 2)["error"]["code"], "OUTPUT_EXISTS");
    j["output_dir"] = json!("stale");
    j["params"]["scene_sha256"] = json!("0".repeat(64));
    assert_eq!(d.run("patch", &j, 2)["error"]["code"], "REVISION_CONFLICT");
    assert!(!d.0.join("stale").exists());
    assert_eq!(fs::read(d.0.join("scene.json")).unwrap(), original);
    j["params"] = json!({});
    patch["ops"][0]["transform"]["translation"] = json!([1.07, 0, 0.78]);
    patch["validate"]["reject_on"] = json!(["fatal", "error"]);
    d.write("patch.json", &patch);
    for preview in [true, false] {
        j["dry_run"] = json!(preview);
        let v = d.run("patch", &j, 3);
        assert_eq!(v["result"]["applied"], false);
        assert_eq!(v["artifacts"], json!([]));
        if preview {
            assert_eq!(v["result"]["would_apply"], false);
            assert_eq!(v["result"]["would_write"], json!([]));
            assert!(!v["diagnostics"].as_array().unwrap().is_empty());
        }
        assert!(!d.0.join("stale").exists());
    }
}
#[test]
fn preview_discloses_captures_in_both_patch_forms() {
    let d = Temp::new("preview");
    let mut j = job(json!({"scene":fixture("windowed-wall/scene.json"),"patch":"edit.json"}));
    j["dry_run"] = json!(true);
    for patch in [
        load("windowed-wall/patch-move-post.json"),
        json!({"s":"WindowedWall","r":1,"id":"move","do":[["move_to","post",[1.8,0,0.78]]],
          "check":"affected","see":{"target":"post","dir":"front"}}),
    ] {
        d.write("edit.json", &patch);
        let v = d.run("patch", &j, 0);
        assert_eq!(v["result"]["would_apply"], true);
        assert_eq!(v["result"]["applied"], false);
        assert_eq!(
            v["result"]["would_write"],
            json!(["scene.json", "captures", "keel_result.json"])
        );
        assert_eq!(v["artifacts"], json!([]));
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
    }
}

#[test]
fn compile_publishes_only_complete_handoffs() {
    let d = Temp::new("compile");
    let mut j = job(json!({"scene":fixture("door/bound.json")}));
    j["params"] = json!({"base_name":"door","uv_handoff":["door"],"bake_handoff":[{"part":"door","pair_id":"pair","cage_offset":0.003}]});
    j["output_dir"] = json!("export");
    let v = d.run("compile", &j, 0);
    for a in v["artifacts"].as_array().unwrap() {
        let path = a["path"].as_str().unwrap();
        assert!(std::path::Path::new(path).is_relative());
        assert!(d.0.join("export").join(path).is_file())
    }
    assert!(d.0.join("export/uv/door/uv_handoff_export.json").is_file());
    assert!(d.0.join("export/bake/bake_handoff.json").is_file());
    j["output_dir"] = json!("partial");
    j["params"]["uv_handoff"] = json!(["door", "missing_part"]);
    d.run("compile", &j, 2);
    assert!(!d.0.join("partial").exists());
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
}

#[test]
fn feature_guides_match_discovery_and_package_files() {
    let d = Temp::new("guides");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let info = d.call(&["describe", "--json"], "", 0);
    let list = d.call(&["describe", "--features", "--json"], "", 0);
    assert_eq!(info["documentation"]["index"], "docs/usage.md");
    assert_eq!(list["index"], info["documentation"]["index"]);
    let index = fs::read_to_string(root.join("docs/usage.md")).unwrap();
    let mut ids = std::collections::HashSet::new();
    for guide in list["features"].as_array().unwrap() {
        let id = guide["name"].as_str().unwrap();
        assert!(ids.insert(id), "{id}");
        let doc = format!("docs/features/{id}.md");
        assert_eq!(guide["doc"], doc);
        let source = fs::read_to_string(root.join(doc)).unwrap();
        assert!(source.contains("](../usage.md)"));
        assert!(index.contains(&format!("](features/{id}.md)")));
        assert!(!guide["description"].as_str().unwrap().is_empty());
        let feature = d.call(&["describe", "--feature", id, "--json"], "", 0);
        assert_eq!(feature["feature"], *guide);
        assert_eq!(feature["markdown"], source);
    }
    for key in [
        &info["operations"],
        &info["features"],
        &info["session"]["only"],
    ] {
        for entry in key.as_array().into_iter().flatten() {
            assert!(ids.contains(entry.as_str().unwrap()), "{entry}");
        }
    }
    let bad = d.call(&["describe", "--feature", "../README", "--json"], "", 2);
    assert_eq!(bad["error"]["code"], "UNKNOWN_FEATURE");
}
