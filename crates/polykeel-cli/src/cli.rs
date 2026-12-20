use crate::{Error, Result, lifecycle, serve};
use clap::{Args, Parser, Subcommand};
use polykeel_engine::Session;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    name = "polykeel",
    version,
    about = "Headless scene modeling and validation",
    after_help = "JSON jobs\n  polykeel describe --json\n  polykeel describe --features --json\n  polykeel describe --feature <name> --json\n  polykeel describe <op> --schema --json\n  polykeel <op> --request job.json|- --json",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List capabilities without initializing a GPU.
    Describe,
    Build {
        scene: PathBuf,
    },
    Check {
        scene: PathBuf,
        #[arg(long,default_value="all",value_parser=["all","affected"])]
        scope: String,
        #[arg(long,num_args=1..,value_delimiter=',')]
        checks: Vec<String>,
    },
    Inspect {
        scene: PathBuf,
        #[arg(long)]
        request: Option<String>,
        #[arg(long, default_value = "artifacts")]
        out_dir: PathBuf,
    },
    /// Shorthand for inspect with one target and direction.
    Capture(Box<Capture>),
    Patch {
        scene: PathBuf,
        patch_json: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "artifacts")]
        artifact_dir: PathBuf,
        #[arg(long)]
        compact: bool,
        #[arg(long)]
        expand: bool,
        #[arg(long)]
        dry_run: bool,
    },
    Compile {
        scene: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long,default_value="glb",value_parser=["glb","obj"])]
        format: String,
        #[arg(long,default_value="gltf",value_parser=["gltf","unity","unreal","godot"])]
        preset: String,
        #[arg(long,default_value="preserve",value_parser=["preserve","origin","bottom_center","bounds_center"])]
        pivot: String,
        #[arg(long)]
        embed_textures: bool,
    },
    Serve {
        #[arg(long, required = true)]
        stdio: bool,
        /// One in-flight request. Use the default mode for concurrent cancellation.
        #[arg(long)]
        sequential: bool,
        #[arg(long, default_value_t = 120)]
        idle_timeout_secs: u64,
        #[arg(long, default_value = "artifacts")]
        artifact_dir: PathBuf,
    },
}

#[derive(Args)]
struct Capture {
    scene: PathBuf,
    target: String,
    direction: String,
    /// Aim at [x,y,z] in the requested space. The subject selection is unchanged.
    #[arg(long)]
    look_at: Option<String>,
    #[arg(long, default_value = "quick384")]
    preset: String,
    #[arg(long,value_parser=parse_size)]
    size: Option<Value>,
    #[arg(long)]
    style: Option<String>,
    #[arg(long)]
    mode: Option<String>,
    #[arg(long)]
    isolate: bool,
    #[arg(long,num_args=1..,value_delimiter=',')]
    hide: Vec<String>,
    #[arg(long)]
    wire_color: Option<String>,
    #[arg(long)]
    wire_width: Option<f64>,
    #[arg(long)]
    distance: Option<f64>,
    #[arg(long,default_value="auto",value_parser=["auto","orthographic","perspective"])]
    projection: String,
    #[arg(long)]
    fov: Option<f64>,
    #[arg(long)]
    ortho_height: Option<f64>,
    #[arg(long)]
    padding: Option<f64>,
    #[arg(long)]
    context_rings: Option<u32>,
    #[arg(long)]
    space: Option<String>,
    #[arg(long, default_value = "artifacts")]
    out_dir: PathBuf,
}

fn parse_size(s: &str) -> std::result::Result<Value, String> {
    let n = |s: &str| {
        s.parse::<u32>()
            .map_err(|_| "expected WxH or N".to_string())
    };
    Ok(match s.split_once(['x', 'X']) {
        Some((w, h)) => json!([n(w)?, n(h)?]),
        None => json!(n(s)?),
    })
}
fn input(s: &str) -> Result<Value> {
    let v = if s.trim_start().starts_with(['{', '[']) {
        serde_json::from_str(s)?
    } else {
        serde_json::from_slice(&fs::read(s)?)?
    };
    Ok(v)
}

impl Capture {
    fn request(&self) -> Result<Value> {
        let mut v = json!({"target":self.target,"direction":self.direction,"preset":self.preset,
            "size":self.size,"style":self.style,"mode":self.mode,"isolate":self.isolate,
            "hide":self.hide,"wire_color":self.wire_color,"wire_width":self.wire_width,
            "ortho_height":self.ortho_height,"padding":self.padding,"context_rings":self.context_rings,"space":self.space,
            "distance":self.distance,"fov_deg":self.fov});
        for f in [
            self.distance,
            self.wire_width,
            self.fov,
            self.ortho_height,
            self.padding,
        ]
        .into_iter()
        .flatten()
        {
            if !f.is_finite() {
                return Err(Error::params("expected finite value"));
            }
        }
        v.as_object_mut().unwrap().retain(|_, x| !x.is_null());
        if let Some(point) = &self.look_at {
            v["look_at"] = serde_json::from_str::<[f64; 3]>(point)
                .map(|p| json!(p))
                .map_err(|_| Error::params("look_at requires [x,y,z]"))?;
        }
        if self.direction.starts_with('[') {
            v["direction"] = serde_json::from_str(&self.direction)?;
        }
        if self.target.contains(',') {
            v["target"] = json!(self.target.split(',').collect::<Vec<_>>());
        }
        if self.projection != "auto" {
            v["projection"] = json!(self.projection);
        }
        if self.mode.as_deref() == Some("crease_mask") {
            v["crease_mask_channel"] = json!("crease");
        }
        Ok(v)
    }
}

fn one_shot(s: &mut Session, cmd: Command) -> Result<Value> {
    use Command::*;
    let path = match &cmd {
        Build { scene }
        | Check { scene, .. }
        | Inspect { scene, .. }
        | Patch { scene, .. }
        | Compile { scene, .. } => scene,
        Capture(c) => &c.scene,
        Describe => return serve::execute(s, "describe", json!({}), Path::new(".")),
        _ => unreachable!(),
    };
    s.load_path(path, false, None)?;
    let here = Path::new(".");
    match cmd {
        Build { .. } => serve::execute(s, "build", json!({}), here),
        Check { scope, checks, .. } => {
            let mut p = json!({"scope":scope});
            if !checks.is_empty() {
                p["checks"] = json!(checks);
            }
            serve::execute(s, "check", p, here)
        }
        Inspect {
            request, out_dir, ..
        } => {
            let p = match request {
                Some(r) => input(&r)?,
                None => {
                    s.build()?;
                    let bounds = s
                        .world()?
                        .bounds
                        .ok_or_else(|| Error::params("no scene bounds"))?;
                    json!({"target":bounds})
                }
            };
            serve::execute(s, "inspect", p, &out_dir)
        }
        Capture(c) => serve::execute(s, "inspect", c.request()?, &c.out_dir),
        Patch {
            patch_json,
            out,
            artifact_dir,
            compact,
            expand,
            dry_run,
            ..
        } => {
            let request = input(&patch_json)?;
            if compact && request.get("do").is_none() {
                return Err(Error::params("--compact expects do"));
            }
            let p = json!({"request":request,"expand":expand,"dry_run":dry_run});
            let result = serve::execute(s, "patch", p, &artifact_dir)?;
            if let Some(out) = out
                && !expand
                && !dry_run
                && result["applied"] == true
            {
                if s.has_source_edits() {
                    return Err(Error::params(
                        "A multi-file patch needs patch --request with a fresh output_dir",
                    ));
                }
                let data = if result.get("new_review_revision").is_some() {
                    serde_json::to_vec_pretty(&s.review_state())?
                } else {
                    serde_json::to_vec_pretty(s.document()?)?
                };
                // create_new also protects the source through hard links and path aliases.
                fs::File::create_new(out)?.write_all(&data)?;
            }
            Ok(result)
        }
        Compile {
            out_dir,
            name,
            format,
            preset,
            pivot,
            embed_textures,
            ..
        } => serve::execute(
            s,
            "compile",
            json!({"out_dir":out_dir,"base_name":name,
                "format":format,"preset":preset,"pivot":pivot,"embed_textures":embed_textures}),
            here,
        ),
        _ => unreachable!(),
    }
}

pub fn run() -> Result<ExitCode> {
    if std::env::args_os().skip(1).any(|arg| arg == "--json") {
        return Ok(crate::agent::run());
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if !e.use_stderr() => {
            e.print()?;
            return Ok(ExitCode::SUCCESS);
        }
        Err(e) => return Err(Error::params(e)),
    };
    match cli.command {
        Command::Serve {
            idle_timeout_secs,
            artifact_dir,
            sequential,
            ..
        } => {
            let sequential = sequential
                || std::env::var_os("POLYKEEL_STDIO_SEQUENTIAL").is_some_and(|v| v == "1");
            lifecycle::run(idle_timeout_secs, artifact_dir, sequential)?;
            Ok(ExitCode::SUCCESS)
        }
        cmd => {
            let mut session = Session::new();
            let result = one_shot(&mut session, cmd);
            session.shutdown();
            let v = result?;
            writeln!(io::stdout().lock(), "{v}")?;
            if v["passed"] == false || (v["applied"] == false && v["dry_run"] != true) {
                Ok(ExitCode::from(3))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
    }
}
