//! File-only mesh interchange and versioned build publication.
#![forbid(unsafe_code)]

mod asset;
pub mod gltf_io;
pub mod handoff_io;
mod indexed;
pub mod inventory;
pub mod obj_io;
pub mod publish;
pub mod texture_io;
pub mod types;

pub use asset::*;
pub use gltf_io::*;
pub use handoff_io::*;
pub use indexed::*;
pub use obj_io::*;
pub use publish::{compile_and_publish, compile_with_losses};
pub use texture_io::*;
pub use types::*;

use polykeel_core::{DiagnosticCode, PolykeelError};
use std::{
    fmt::Display,
    fs,
    path::{Component, Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, PolykeelError>;

fn invalid(message: impl Display) -> PolykeelError {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::InvalidGeometry,
        message: message.to_string(),
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| invalid(format!("{}: {e}", path.display())))
}

fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    fs::write(path, data).map_err(|e| invalid(format!("{}: {e}", path.display())))
}

fn relative_file(base: &Path, name: &str) -> Result<PathBuf> {
    companion(base, name)?.ok_or_else(|| invalid(format!("missing companion file {name}")))
}

/// Missing optional material files do not make geometry unreadable. Reject
/// paths outside the source tree even when a caller allows missing files.
fn companion(base: &Path, name: &str) -> Result<Option<PathBuf>> {
    let path = Path::new(name);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        || name.contains(':')
    {
        return Err(invalid("invalid companion path"));
    }
    let base = base.canonicalize().map_err(invalid)?;
    let root = base
        .parent()
        .ok_or_else(|| invalid("missing companion directory"))?;
    let file = match root.join(path).canonicalize() {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(invalid(e)),
    };
    if !file.starts_with(root) || !file.is_file() {
        return Err(invalid("invalid companion file"));
    }
    Ok(Some(file))
}
