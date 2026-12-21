use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const EXE: &str = env!("CARGO_BIN_EXE_polykeel");
const WALL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/windowed-wall/scene.json"
);

struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("polykeel-3c-{}-{label}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn command(args: &[&str], code: i32) -> Value {
    let output = Command::new(EXE).args(args).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    })
    .unwrap()
}
fn png(v: &Value, w: u32, h: u32) {
    let bytes = fs::read(v["paths"][0].as_str().unwrap()).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[16..20], &w.to_be_bytes());
    assert_eq!(&bytes[20..24], &h.to_be_bytes());
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(w.into()), Some(h.into()))
    );
    assert!(v["cameras"][0].is_object());
}
#[test]
fn one_shot() {
    let tmp = Temp::new("cli");
    let dir = tmp.0.to_str().unwrap();
    assert_eq!(command(&["describe"], 0)["gpu_initialized"], false);
    png(&command(&["inspect", WALL, "--out-dir", dir], 0), 384, 384);
    assert!(
        command(&["build", WALL], 0)["total_triangles"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        command(&["check", WALL, "--checks", "support"], 0)["passed"],
        true
    );
    assert_eq!(
        command(&["check", WALL, "--scope", "all"], 3)["diagnostics"][0]["check_id"],
        "door_sweep"
    );
    png(
        &command(
            &[
                "capture",
                WALL,
                "door",
                "front",
                "--isolate",
                "--style",
                "lit_wire",
                "--wire-color",
                "#FFB020",
                "--size",
                "320x240",
                "--out-dir",
                dir,
            ],
            0,
        ),
        320,
        240,
    );
    let result = command(
        &[
            "compile",
            WALL,
            "--name",
            "wall",
            "--format",
            "glb",
            "--out-dir",
            dir,
        ],
        0,
    );
    let glb = fs::read(result["geometry_path"].as_str().unwrap()).unwrap();
    assert_eq!(&glb[..4], b"glTF");
    for key in ["meta_path", "report_path", "build_path"] {
        let path = Path::new(result[key].as_str().unwrap());
        assert!(
            serde_json::from_slice::<Value>(&fs::read(path).unwrap())
                .unwrap()
                .is_object()
        );
    }
}

fn movement() -> Value {
    json!({"s":"WindowedWall","r":1,"id":"move","do":[["move_to","post",[1.8,0,0.78]]],"check":"affected"})
}

#[test]
fn patch_protects_input() {
    let tmp = Temp::new("patch");
    let scene = tmp.0.join("원본.json");
    let out = tmp.0.join("new.json");
    fs::copy(WALL, &scene).unwrap();
    let input = scene.to_str().unwrap();
    let dest = out.to_str().unwrap();
    let request = movement().to_string();
    let expanded = command(
        &[
            "patch",
            input,
            &request,
            "--compact",
            "--expand",
            "--out",
            dest,
        ],
        0,
    );
    assert_eq!(expanded["ops"][0]["op"], "set_transform");
    assert!(!out.exists());
    command(&["patch", input, &request, "--out", input], 1);
    command(&["patch", input, &expanded.to_string(), "--out", dest], 0);
    assert_eq!(command(&["check", dest], 0)["passed"], true);
    assert_eq!(fs::read(WALL).unwrap(), fs::read(&scene).unwrap());
    assert!(command(&["check", input, "--scope", "bad"], 2)["error"].is_object());
}

struct Client {
    child: Child,
    lines: Receiver<String>,
    id: u32,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    fn new(args: &[&str]) -> Self {
        let mut child = Command::new(EXE)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            id: 0,
        }
    }
    fn send(&mut self, s: &str) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(s.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }
    fn read(&self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(45))
            .expect("expected a protocol line");
        serde_json::from_str(&line).unwrap()
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let request = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        self.send(&format!("{request}\r\n"));
        let response = self.read();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], self.id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }
    fn exited(&mut self) {
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "child did not exit"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert!(self.child.wait().unwrap().success());
        assert!(self.lines.recv_timeout(Duration::from_secs(1)).is_err());
    }
}

#[test]
fn raw_session() {
    let tmp = Temp::new("rpc");
    let mut c = Client::new(&[
        "serve",
        "--stdio",
        "--artifact-dir",
        tmp.0.to_str().unwrap(),
    ]);
    assert_eq!(
        c.rpc("describe", json!({"protocol_versions":[1]}))["protocol_version"],
        1
    );
    assert_eq!(c.rpc("load", json!({"path":WALL}))["revision"], 1);
    assert_eq!(
        c.rpc("check", json!({}))["diagnostics"][0]["check_id"],
        "door_sweep"
    );
    let preview = c.rpc("patch", json!({"request":movement(),"dry_run":true}));
    assert_eq!(preview["would_apply"], true);
    assert_eq!(c.rpc("status", json!({}))["revision"], 1);
    let result = c.rpc("patch", movement());
    assert_eq!(result["new_revision"], 2);
    assert_eq!(c.rpc("patch", movement()), result);
    assert_eq!(c.rpc("check", json!({}))["diagnostics"], json!([]));
    png(
        &c.rpc(
            "inspect",
            json!({"target":"door","dir":"front","preset":"quick384"}),
        ),
        384,
        384,
    );
    assert_eq!(
        c.rpc("cancel", json!({"request_id":1}))["status"],
        "completed"
    );
    assert_eq!(c.rpc("close", json!({"scope":"session"}))["closed"], true);
    c.exited();
}

#[test]
fn sequential_session_preserves_revision_checks_and_shutdown() {
    let mut c = Client::new(&["serve", "--stdio", "--sequential"]);
    c.send("{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"status\"}\n");
    assert_eq!(c.read()["error"]["code"], -32002);
    assert_eq!(
        c.rpc("describe", json!({"protocol_versions":[1]}))["protocol_version"],
        1
    );
    assert_eq!(c.rpc("load", json!({"path":WALL}))["revision"], 1);
    assert_eq!(
        c.rpc("patch", json!({"request":movement(),"dry_run":true}))["would_apply"],
        true
    );
    assert_eq!(c.rpc("status", json!({}))["revision"], 1);
    let changed = c.rpc("patch", movement());
    assert_eq!(changed["new_revision"], 2);
    assert_eq!(c.rpc("patch", movement()), changed);
    assert_eq!(
        c.rpc("cancel", json!({"request_id":1}))["status"],
        "completed"
    );
    assert_eq!(c.rpc("close", json!({"scope":"session"}))["closed"], true);
    c.exited();
}

#[test]
fn stdio_requires_ids_and_can_reopen_a_scene() {
    assert_eq!(command(&["serve"], 2)["error"]["code"], -32602);
    let mut c = Client::new(&["serve", "--stdio"]);
    let describe = c.rpc("describe", json!({"protocol_versions":[1]}));
    assert_eq!(describe["gpu_initialized"], false);
    assert_eq!(
        c.rpc("load", json!({"path":WALL}))["scene_id"],
        "WindowedWall"
    );
    for (request, code) in [
        (
            json!({"jsonrpc":"2.0","method":"close","params":{"scope":"scene"}}),
            -32600,
        ),
        (json!({"jsonrpc":"2.0","id":"x","method":"unknown"}), -32601),
    ] {
        c.send(&format!("{request}\n"));
        let reply = c.read();
        assert_eq!(reply["id"], request["id"]);
        assert_eq!(reply["error"]["code"], code);
        assert!(reply.get("result").is_none());
    }
    assert_eq!(c.rpc("status", json!({}))["revision"], 1);
    c.rpc("close", json!({"scope":"scene"}));
    assert!(c.rpc("status", json!({}))["scene_id"].is_null());
    c.rpc("load", json!({"path":WALL}));
    c.rpc("close", json!({"scope":"session"}));
    c.exited();
}

#[test]
fn stdio_indexed_mesh_roundtrip() {
    let tmp = Temp::new("stdio-indexed");
    let positions = tmp.0.join("in.f64");
    let triangles = tmp.0.join("in.u32");
    fs::write(
        &positions,
        [0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    fs::write(
        &triangles,
        [0, 1, 2, 0, 2, 3]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let mut c = Client::new(&["serve", "--stdio"]);
    c.rpc("describe", json!({"protocol_versions":[1]}));
    let input =
        json!({"mesh":{"part":"tile","positions":positions,"triangles":triangles,"prepare":true}});
    assert_eq!(c.rpc("load", input)["revision"], 1);
    fs::remove_file(positions).unwrap();
    fs::remove_file(triangles).unwrap();
    let query = json!({"kind":"select","part":"tile","selector":{
        "domain":"face","nearest":[0.7,0.3,0],
        "where":{"geometric":{"kind":"island","vertex":0}},
        "guard":{"expected_count":1}
    }});
    let hit = &c.rpc("query", query)["selections"][0];
    assert_eq!(hit["indices"], json!([0]));
    let patch = json!({"request":{
        "schema_version":1,"scene_id":"tile","operation_id":"cut","base_revision":1,
        "ops":[{"op":"insert_modifier","part":"tile","modifier":{
            "id":"split","kind":"mesh_edit","enabled":true,
            "edits":[{"op":"subdivide_selected","levels":1,"target":{
                "part":"tile","kind":"face","indices":hit["indices"],"revision":1,
                "snapshot_hash":hit["snapshot_hash"]
            }}]
        }}]
    }});
    let result = c.rpc("patch", patch);
    assert_eq!(result["new_revision"], 2);
    assert_eq!(result["extensions"]["indexed"]["faces"], 5);
    let saved = c.rpc(
        "compile",
        json!({"format":"buffers","out_dir":tmp.0.join("out"),"revision":2}),
    );
    assert_eq!(saved["triangle_count"], 6);
    c.rpc("close", json!({"scope":"scene"}));
    c.rpc(
        "load",
        json!({"mesh":{"part":"again","positions":saved["positions"],
        "triangles":saved["triangles"],"edges":saved["edges"]}}),
    );
    let info = &c.rpc("query", json!({"kind":"mesh"}))["indexed"];
    assert_eq!(info["triangles"], 6);
    assert_eq!(info["vertices"], 7);
    c.rpc("close", json!({"scope":"session"}));
    c.exited();
}

#[test]
fn eof_and_framing() {
    for args in [
        &["serve", "--stdio"][..],
        &["serve", "--stdio", "--sequential"],
    ] {
        let mut c = Client::new(args);
        c.send("broken\n[]\n{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"load\"}\n");
        for code in [-32700, -32600, -32002] {
            assert_eq!(c.read()["error"]["code"], code);
        }
        c.send("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"describe\",\"params\":{\"protocol_versions\":[2]}}\n");
        assert_eq!(c.read()["error"]["code"], -32602);
        c.send("{\"jsonrpc\":\"2.0\",\"id\":\"한");
        c.send("글\",\"method\":\"describe\",\"params\":{\"protocol_versions\":[1]}}\n");
        assert_eq!(c.read()["id"], "한글");
        c.send(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"close\",\"params\":{\"scope\":\"session\"}}",
    );
        drop(c.child.stdin.take());
        c.exited();
    }
}

#[test]
fn cancel_queued_patch_during_capture() {
    let tmp = Temp::new("cancel");
    let mut c = Client::new(&[
        "serve",
        "--stdio",
        "--artifact-dir",
        tmp.0.to_str().unwrap(),
    ]);
    c.rpc("describe", json!({"protocol_versions":[1]}));
    c.rpc("load", json!({"path":WALL}));
    // Submit in one write while the first inspect is still initializing the renderer.
    let requests = [
        json!({"jsonrpc":"2.0","id":10,"method":"inspect","params":{"target":"wall","direction":"front"}}),
        json!({"jsonrpc":"2.0","id":11,"method":"patch","params":movement()}),
        json!({"jsonrpc":"2.0","id":12,"method":"cancel","params":{"request_id":11}}),
        json!({"jsonrpc":"2.0","id":13,"method":"status"}),
    ];
    c.send(
        &requests
            .iter()
            .map(|r| format!("{r}\n"))
            .collect::<String>(),
    );
    let mut responses = std::collections::BTreeMap::new();
    for _ in 0..4 {
        let response = c.read();
        responses.insert(response["id"].as_u64().unwrap(), response);
    }
    png(&responses[&10]["result"], 384, 384);
    assert_eq!(responses[&11]["error"]["code"], -32800);
    assert_eq!(responses[&12]["result"]["status"], "accepted");
    assert_eq!(responses[&13]["result"]["revision"], 1);
    assert_eq!(c.rpc("status", json!({}))["revision"], 1);
    assert_eq!(c.rpc("patch", movement())["new_revision"], 2);
    drop(c.child.stdin.take());
    c.exited();
}
#[test]
fn idle_with_open_pipe() {
    for sequential in [false, true] {
        let mut args = vec!["serve", "--stdio", "--idle-timeout-secs", "1"];
        if sequential {
            args.push("--sequential");
        }
        let mut c = Client::new(&args);
        let start = Instant::now();
        c.exited();
        assert!(start.elapsed() >= Duration::from_millis(950));
    }
}

#[test]
fn broken_pipe() {
    let mut child = Command::new(EXE)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let mut c = Client {
        child,
        lines: mpsc::channel().1,
        id: 0,
    };
    c.send("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"describe\",\"params\":{\"protocol_versions\":[1]}}\n");
    c.exited();
}
