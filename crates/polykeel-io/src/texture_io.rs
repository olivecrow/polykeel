use crate::{Result, invalid, read, write};
use image::ImageFormat;
use polykeel_core::{ContentHash, DVec2};
use polykeel_ir::{MaterialDef, TextureBinding, TextureSlot};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct VerifiedTexture {
    pub bytes: Vec<u8>,
    pub hash: String,
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
}

pub fn load_and_verify_texture(
    path: &Path,
    expected_hash: Option<&str>,
) -> Result<VerifiedTexture> {
    let bytes = read(path)?;
    let hash = ContentHash::from_bytes(&bytes).to_string();
    if expected_hash.is_some_and(|expected| expected != hash) {
        return Err(invalid(format!(
            "{}: texture hash mismatch",
            path.display()
        )));
    }
    let format = image::guess_format(&bytes).map_err(invalid)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(invalid("expected a PNG or JPEG texture"));
    }
    let image = image::load_from_memory_with_format(&bytes, format).map_err(invalid)?;
    Ok(VerifiedTexture {
        bytes,
        hash,
        width: image.width(),
        height: image.height(),
        format,
    })
}

impl VerifiedTexture {
    pub(crate) fn copy_relative(&self, model: &Path) -> Result<String> {
        let name = format!(
            "tex_{}.{}",
            &self.hash[7..],
            self.format.extensions_str()[0]
        );
        let path = model.with_file_name(&name);
        if path.exists() {
            if read(&path)? != self.bytes {
                return Err(invalid("texture path collision"));
            }
        } else {
            write(&path, &self.bytes)?;
        }
        Ok(name)
    }
}

// The engine resolves resource IDs to local URIs before file interchange.
pub(crate) fn albedo<'a>(
    material: &'a MaterialDef,
    losses: &mut Vec<String>,
) -> Result<Option<(&'a TextureBinding, VerifiedTexture)>> {
    for slot in material
        .textures
        .keys()
        .filter(|s| **s != TextureSlot::Albedo)
    {
        losses.push(format!("{slot:?} texture omitted"));
    }
    let Some(binding) = material.textures.get(&TextureSlot::Albedo) else {
        return Ok(None);
    };
    let uri = binding
        .uri
        .as_deref()
        .ok_or_else(|| invalid("unresolved albedo texture URI"))?;
    let hash = binding
        .extensions
        .get("hash")
        .map(|v| v.as_str().ok_or_else(|| invalid("invalid texture hash")))
        .transpose()?;
    Ok(Some((
        binding,
        load_and_verify_texture(Path::new(uri), hash)?,
    )))
}

/// A binding may contain an unapplied glTF transform in its extensions.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct TextureTransform {
    offset: Option<DVec2>,
    rotation: Option<f64>,
    scale: Option<DVec2>,
    pub tex_coord: Option<usize>,
}

impl TextureTransform {
    pub fn read(binding: &TextureBinding, count: usize) -> Result<Option<Self>> {
        let Some(value) = binding.extensions.get("KHR_texture_transform") else {
            return Ok(None);
        };
        let transform: Self = serde_json::from_value(value.clone()).map_err(invalid)?;
        if transform.tex_coord.is_some_and(|i| i >= count) {
            return Err(invalid("invalid transform texCoord"));
        }
        Ok(Some(transform))
    }

    pub fn apply(&self, uv: DVec2) -> DVec2 {
        DVec2::from_angle(self.rotation.unwrap_or_default())
            .rotate(uv * self.scale.unwrap_or(DVec2::ONE))
            + self.offset.unwrap_or_default()
    }
}

/// A self-contained scalar field. Never apply display gamma to height data.
pub fn height_image(png_hex: &str) -> Result<(usize, usize, Vec<u16>)> {
    if !png_hex.is_ascii() || png_hex.len() > 16 * 1024 * 1024 || !png_hex.len().is_multiple_of(2) {
        return Err(invalid("invalid height_stamp PNG size or encoding"));
    }
    let bytes = (0..png_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&png_hex[i..i + 2], 16).map_err(invalid))
        .collect::<Result<Vec<_>>>()?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| invalid(format!("height_stamp PNG: {e}")))?;
    if !matches!(image.color(), image::ColorType::L8 | image::ColorType::L16) {
        return Err(invalid(
            "height_stamp requires a grayscale PNG (8 or 16 bit, no alpha)",
        ));
    }
    Ok((
        image.width() as usize,
        image.height() as usize,
        image.into_luma16().into_raw(),
    ))
}
