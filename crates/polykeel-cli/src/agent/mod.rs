//! One-shot Keel v1. This module is standalone so each product ships independently.
mod catalog;
mod json;
mod output;
pub mod schema;

use crate::tool;
pub use json::parse;
use output::Stage;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

pub type Result<T> = std::result::Result<T, Failure>;
pub static CANCEL: AtomicBool = AtomicBool::new(false);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_JOB_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct Failure {
    status: u8,
    details: Value,
}
impl Failure {
    pub fn invalid(code: &str, message: impl ToString) -> Self {
        let mut message = message.to_string();
        if message.chars().count() > 240 {
            message = message.chars().take(239).collect();
            message.push('…')
        }
        Self {
            status: 2,
            details: json!({"code":code,"message":message,"retryable":false}),
        }
    }
    pub fn runtime(code: &str, message: impl ToString) -> Self {
        Self {
            status: 1,
            ..Self::invalid(code, message)
        }
    }
    pub fn at(mut self, field: impl AsRef<str>) -> Self {
        if !field.as_ref().is_empty() {
            self.details["field"] = json!(field.as_ref())
        }
        self
    }
    pub fn native(mut self, code: impl Into<Value>) -> Self {
        self.details["native_code"] = code.into();
        self
    }
}
impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::runtime("IO_ERROR", e)
    }
}
pub fn check_cancel() -> Result<()> {
    if CANCEL.load(Ordering::Relaxed) {
        Err(Failure::runtime("CANCELLED", "Job cancelled"))
    } else {
        Ok(())
    }
}

pub struct Job {
    pub base_dir: PathBuf,
    pub op: String,
    pub id: String,
    pub params: Value,
    pub preview: bool,
    pub inline_asset: Option<Value>,
    inputs: std::collections::BTreeMap<String, PathBuf>,
    output: Option<PathBuf>,
}
impl Job {
    pub fn input(&self, key: &str) -> Option<&Path> {
        self.inputs.get(key).map(PathBuf::as_path)
    }
    fn from_value(op: &str, mut v: Value, base: &Path) -> Result<Self> {
        let mut inputs = std::collections::BTreeMap::new();
        let mut inline_asset = None;
        for (role, value) in v["inputs"].as_object_mut().unwrap() {
            if role == "asset" && value.is_object() {
                inline_asset = Some(value.take());
                continue;
            }
            let path = base.join(value.as_str().ok_or_else(|| {
                Failure::invalid("INVALID_INPUT", "Expected a file name")
                    .at(format!("inputs.{role}"))
            })?);
            regular_file(&path, &format!("inputs.{role}"))?;
            inputs.insert(role.clone(), path);
        }
        Ok(Self {
            base_dir: base.to_owned(),
            op: op.into(),
            id: v["request_id"].as_str().unwrap().into(),
            inline_asset,
            params: v["params"].take(),
            preview: v["dry_run"] == true,
            inputs,
            output: v["output_dir"].as_str().map(|p| base.join(p)),
        })
    }
}
pub fn regular_file(path: &Path, role: &str) -> Result<()> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(_) => Err(Failure::invalid("INVALID_INPUT", "Expected a regular file").at(role)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(Failure::invalid("INPUT_NOT_FOUND", "Input file not found").at(role))
        }
        Err(e) => Err(Failure::from(e).at(role)),
    }
}
#[derive(Default)]
pub struct Report {
    pub passed: Option<bool>,
    pub result: Value,
    pub diagnostics: Vec<Value>,
    pub files: Vec<(&'static str, String)>,
}
impl Report {
    pub fn new(result: Value) -> Self {
        Self {
            result,
            ..Self::default()
        }
    }
}

fn read_job(source: &str) -> Result<(PathBuf, Value)> {
    let mut data = Vec::new();
    let mut base = std::env::current_dir()?;
    if source == "-" {
        io::stdin()
            .lock()
            .take(MAX_JOB_BYTES + 1)
            .read_to_end(&mut data)?;
    } else {
        let path = base.join(source);
        regular_file(&path, "request")?;
        fs::File::open(&path)?
            .take(MAX_JOB_BYTES + 1)
            .read_to_end(&mut data)?;
        base = path.parent().unwrap().to_owned();
    }
    if data.len() as u64 > MAX_JOB_BYTES {
        return Err(Failure::invalid(
            "REQUEST_TOO_LARGE",
            "Move large data to input files",
        ));
    }
    let mut request = parse(&data, "request")?;
    if request["inputs"]["asset"].is_object() {
        polykeel_engine::asset::exact_coordinates(
            &data,
            &["inputs", "asset"],
            &mut request["inputs"]["asset"],
        )
        .map_err(|e| Failure::invalid("INVALID_INPUT", e).at("inputs.asset"))?;
    }
    Ok((base, request))
}

fn dispatch(args: &[&str], out: &mut Value) -> Result<u8> {
    let Some(&op) = args.first() else {
        return Err(Failure::invalid("INVALID_ARGUMENTS", "Missing operation"));
    };
    let describe = op == "describe";
    let selected = if describe {
        args.get(1).copied().unwrap_or("")
    } else {
        op
    };
    let known = tool::OPS.contains(&selected);
    if known {
        out["operation"] = json!(selected)
    }
    let identity = json!({"tool":tool::NAME,"interface_version":1,"version":VERSION,"sdk_revision":tool::SDK_REVISION});
    if args == ["describe", "--json"] {
        *out = identity;
        out["operations"] = json!(tool::OPS);
        out["release_tag"] = json!(option_env!("KEEL_RELEASE_TAG"));
        out["limits"] = json!({"request_bytes":MAX_JOB_BYTES});
        tool::describe(out);
        out["documentation"] = json!({
            "index": catalog::INDEX,
            "list": "describe --features --json",
            "read": "describe --feature <name> --json"
        });
        return Ok(0);
    }
    match args {
        ["describe", "--features", "--json"] => {
            *out = catalog::describe(identity, None)?;
            return Ok(0);
        }
        ["describe", "--feature", name, "--json"] => {
            *out = catalog::describe(identity, Some(name))?;
            return Ok(0);
        }
        _ => {}
    }
    if let ["describe", _, "--schema", "--json"] = args {
        if !known {
            return Err(Failure::invalid("UNKNOWN_OPERATION", "See describe --json"));
        }
        let schema = tool::spec(selected).describe();
        *out = identity;
        out["operation"] = json!(selected);
        out.as_object_mut()
            .unwrap()
            .extend(schema.as_object().unwrap().clone());
        return Ok(0);
    }
    let [_, "--request", source, "--json"] = args else {
        if !known && !describe {
            return Err(Failure::invalid("UNKNOWN_OPERATION", "See describe --json"));
        }
        return Err(Failure::invalid(
            "INVALID_ARGUMENTS",
            "Expected <op> --request job.json|- --json or describe [<op> --schema] --json",
        ));
    };
    let (base, request) = read_job(source)?;
    if let Some(id) = request["request_id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    {
        out["request_id"] = json!(id)
    }
    if !known || describe {
        return Err(Failure::invalid("UNKNOWN_OPERATION", "See describe --json"));
    }
    let spec = tool::spec(op);
    if request.get("interface_version").is_some_and(|v| v != 1) {
        return Err(
            Failure::invalid("UNSUPPORTED_VERSION", "Expected interface_version 1")
                .at("interface_version"),
        );
    }
    if request.get("if_revision").is_some() {
        return Err(Failure::invalid(
            "UNSUPPORTED_REVISION",
            "File jobs do not have a live revision",
        )
        .at("if_revision"));
    }
    if request["dry_run"] == true && !spec.preview {
        return Err(
            Failure::invalid("UNSUPPORTED_PREVIEW", "This operation has no preview").at("dry_run"),
        );
    }
    if spec.preview && request["dry_run"] != true && request.get("output_dir").is_none() {
        return Err(
            Failure::invalid("MISSING_FIELD", "A write needs a new destination").at("output_dir"),
        );
    }
    schema::validate(&request, &spec.request(), "")?;
    let job = Job::from_value(op, request, &base)?;
    ctrlc::set_handler(|| CANCEL.store(true, Ordering::Relaxed))
        .map_err(|e| Failure::runtime("CANCEL_SETUP_FAILED", e))?;
    let timer = Instant::now();
    let stage = Stage::for_job(&job)?;
    let report = tool::execute(&job, stage.as_ref().map(Stage::path))?;
    check_cancel()?;
    if op == "check" && report.passed.is_none() {
        return Err(Failure::runtime("CHECK_INCOMPLETE", "No verdict"));
    }
    let code = if report.passed == Some(false) { 3 } else { 0 };
    // A check that found defects is still a completed read-only audit.
    if (code == 0 || op == "check")
        && let Some(stage) = stage
    {
        out["artifacts"] = json!(stage.publish(&job, &report)?)
    }
    out["passed"] = json!(report.passed);
    out["result"] = report.result;
    if report.diagnostics.len() > 2
        || report
            .diagnostics
            .iter()
            .any(|d| d.get("parts_total").is_some())
    {
        out["diagnostics_total"] = json!(report.diagnostics.len());
        out["truncated"] = json!(true);
    }
    out["diagnostics"] = Value::Array(report.diagnostics.into_iter().take(2).collect());
    out["elapsed_ms"] = json!(timer.elapsed().as_millis());
    out["ok"] = json!(true);
    Ok(code)
}

pub fn run() -> ExitCode {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string())
        .collect();
    let utf8 = args.iter().all(|s| s.is_ok());
    let args: Vec<_> = args.iter().filter_map(|s| s.as_deref().ok()).collect();
    if utf8 && args == ["--version"] {
        println!("{} {VERSION}", tool::NAME);
        return ExitCode::SUCCESS;
    }
    if utf8 && (args == ["--help"] || args == ["-h"]) {
        println!(
            "{} {VERSION}\n  describe --json\n  describe --features --json\n  describe --feature <name> --json\n  describe <op> --schema --json\n  <op> --request job.json|- --json\nOperations: {}",
            tool::NAME,
            tool::OPS.join(", ")
        );
        return ExitCode::SUCCESS;
    }
    let mut out = json!({"interface_version":1,"tool":tool::NAME,"version":VERSION,"sdk_revision":tool::SDK_REVISION,
        "request_id":null,"operation":null,"ok":false,"passed":null,"result":{},"diagnostics":[],"artifacts":[]});
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !utf8 {
            return Err(Failure::invalid(
                "INVALID_ARGUMENTS",
                "Expected UTF-8 arguments",
            ));
        }
        dispatch(&args, &mut out)
    }))
    .unwrap_or_else(|_| {
        Err(Failure::runtime(
            "INTERNAL_ERROR",
            "Unexpected failure during job",
        ))
    });
    let status = match result {
        Ok(code) => code,
        Err(error) => {
            out["error"] = error.details;
            error.status
        }
    };
    if writeln!(io::stdout().lock(), "{out}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(status)
}

pub(crate) fn save_scene(
    session: &polykeel_engine::Session,
    path: &std::path::Path,
) -> crate::Result<Vec<String>> {
    Stage::save_scene(session, path).map_err(|e| {
        crate::Error::params(e.details["message"].as_str().unwrap_or("scene save failed"))
    })
}
