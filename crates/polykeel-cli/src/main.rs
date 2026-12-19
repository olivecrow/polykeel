mod agent;
mod cli;
mod lifecycle;
mod mcp;
mod serve;
mod tool;

use polykeel_core::PolykeelError;
use serde::Serialize;
use serde_json::{Value, json};
use std::process::ExitCode;

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Serialize)]
struct Error {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}
impl Error {
    fn new(code: i32, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
            data: None,
        }
    }
    fn params(message: impl ToString) -> Self {
        Self::new(-32602, message)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::params(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new(-32603, e)
    }
}
impl From<PolykeelError> for Error {
    fn from(e: PolykeelError) -> Self {
        use polykeel_core::DiagnosticCode;
        let mut err = Self::new(-32000, &e);
        if let PolykeelError::Diagnostic { code, message } = e {
            err.data = Some(json!({"code":code, "message":message,
                "retry_after_reload":code == DiagnosticCode::RevisionConflict}));
        }
        err
    }
}
fn main() -> ExitCode {
    match cli::run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{}", json!({"error":err}));
            ExitCode::from(if err.code == -32602 { 2 } else { 1 })
        }
    }
}
