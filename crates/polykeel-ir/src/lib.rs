//! Polykeel v1 wire types, scene validation and deterministic request expansion.
#![forbid(unsafe_code)]

use polykeel_core::{DiagnosticCode, PolykeelError};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Extensions = BTreeMap<String, Value>;

fn invalid(message: impl Into<String>) -> PolykeelError {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::InvalidGeometry,
        message: message.into(),
    }
}

macro_rules! choices {
    ($($(#[$item:meta])* $name:ident { $($(#[$attr:meta])* $variant:ident),+ })+) => {$(
        $(#[$item])*
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$attr])* $variant),+ }
    )+};
}

pub mod canonical;
pub mod compact;
pub mod handoff;
pub mod patch;
pub mod review;
pub mod scene;
pub mod selector;
mod validation;
mod wire;

pub use compact::*;
pub use handoff::*;
pub use patch::*;
pub use review::*;
pub use scene::*;
pub use selector::*;
