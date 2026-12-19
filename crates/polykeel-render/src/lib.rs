//! Windowless capture of an immutable render scene. All paths are resolved by the caller.
mod camera;
pub mod config;
mod geometry;
pub mod gpu;
mod overlay;
mod pipeline;
pub mod scene;
mod texture;

pub use config::*;
pub use gpu::{CaptureResult, HeadlessRenderer};
use polykeel_core::{DiagnosticCode, PolykeelError};
pub use scene::*;

type Result<T> = std::result::Result<T, PolykeelError>;

fn failed(message: impl std::fmt::Display) -> PolykeelError {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::InspectFailed,
        message: message.to_string(),
    }
}

fn encode_png(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fastest);
    enc.write_header()
        .map_err(failed)?
        .write_image_data(pixels)
        .map_err(failed)?;
    Ok(bytes)
}

/// Absolute per-channel sRGB difference of two equally sized PNG captures.
/// Replay the first capture's camera in the second before comparing.
pub fn diff_images(before: &[u8], after: &[u8]) -> Result<Vec<u8>> {
    let decode = |bytes| {
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map(|img| img.into_rgba8())
            .map_err(failed)
    };
    let mut out = decode(before)?;
    let other = decode(after)?;
    if out.dimensions() != other.dimensions() {
        return Err(failed("image dimensions differ"));
    }
    for (a, b) in out.pixels_mut().zip(other.pixels()) {
        for c in 0..3 {
            a[c] = a[c].abs_diff(b[c]);
        }
        a[3] = 255;
    }
    encode_png(out.width(), out.height(), &out)
}
