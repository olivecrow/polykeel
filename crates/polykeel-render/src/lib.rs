//! Windowless capture of an immutable render scene. All paths are resolved by the caller.
mod camera;
pub mod config;
mod geometry;
pub mod gpu;
mod overlay;
mod pipeline;
pub mod scene;
mod texture;
pub mod visibility;

pub use config::*;
pub use gpu::{CaptureResult, FramePixels, HeadlessRenderer};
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

/// Fit the reference next to the capture without stretching or cropping it.
pub fn reference_pair(path: &std::path::Path, capture: &[u8]) -> Result<Vec<u8>> {
    let frame = image::load_from_memory_with_format(capture, image::ImageFormat::Png)
        .map_err(failed)?
        .into_rgba8();
    let (w, h) = frame.dimensions();
    let source = image::ImageReader::open(path)
        .map_err(failed)?
        .with_guessed_format()
        .map_err(failed)?
        .decode()
        .map_err(failed)?;
    let photo = source
        .resize(w, h, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let mut sheet = image::RgbaImage::from_pixel(w * 2, h, image::Rgba([30, 33, 40, 255]));
    image::imageops::overlay(
        &mut sheet,
        &photo,
        i64::from((w - photo.width()) / 2),
        i64::from((h - photo.height()) / 2),
    );
    image::imageops::replace(&mut sheet, &frame, i64::from(w), 0);
    encode_png(w * 2, h, &sheet)
}
