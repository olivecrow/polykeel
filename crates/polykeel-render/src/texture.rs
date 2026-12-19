use crate::{Result, failed};
use polykeel_core::ContentHash;
use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::SystemTime,
};
use wgpu::*;

struct Entry {
    stamp: (u64, SystemTime),
    hash: ContentHash,
    view: TextureView,
    used: bool,
}

pub(crate) struct TextureCache {
    // A normal or roughness map must never be sampled through an sRGB view.
    images: HashMap<(PathBuf, bool), Entry>,
    pub white: TextureView,
    pub repeat: Sampler,
    pub clamp: Sampler,
}

static SRGB_TO_LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
});

fn linear_to_srgb(v: f32) -> u8 {
    let encoded = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (encoded * 255.).round() as u8
}

fn downsample(src: &[u8], width: usize, height: usize, srgb: bool) -> Vec<u8> {
    let w = (width / 2).max(1);
    let h = (height / 2).max(1);
    let mut dst = Vec::with_capacity(w * h * 4);
    let lut = &*SRGB_TO_LINEAR;
    for y in 0..h {
        let top = 2 * y * width;
        let bottom = (2 * y + 1).min(height - 1) * width;
        for x in 0..w {
            let left = 2 * x;
            let right = (left + 1).min(width - 1);
            let taps = [top + left, top + right, bottom + left, bottom + right];
            for c in 0..4 {
                let values = taps.map(|i| src[4 * i + c]);
                dst.push(if srgb && c < 3 {
                    let sum: f32 = values.iter().map(|&v| lut[v as usize]).sum();
                    linear_to_srgb(sum * 0.25)
                } else {
                    let sum: u16 = values.into_iter().map(u16::from).sum();
                    ((sum + 2) / 4) as u8
                });
            }
        }
    }
    dst
}

fn upload(
    device: &Device,
    queue: &Queue,
    width: u32,
    height: u32,
    data: &[u8],
    srgb: bool,
) -> TextureView {
    let mip_level_count = width.max(height).ilog2() + 1;
    let mut size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("sampled image"),
        size,
        mip_level_count,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut pixels = Cow::Borrowed(data);
    for level in 0..mip_level_count {
        let mut target = texture.as_image_copy();
        target.mip_level = level;
        queue.write_texture(
            target,
            &pixels,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: None,
            },
            size,
        );
        if level + 1 < mip_level_count {
            pixels = Cow::Owned(downsample(
                &pixels,
                size.width as usize,
                size.height as usize,
                srgb,
            ));
            size.width = (size.width / 2).max(1);
            size.height = (size.height / 2).max(1);
        }
    }
    texture.create_view(&Default::default())
}

fn stamp(path: &Path) -> std::io::Result<(u64, SystemTime)> {
    let meta = fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

impl TextureCache {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let sampler = |mode| {
            device.create_sampler(&SamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                mipmap_filter: MipmapFilterMode::Linear,
                // wgpu 31 clamps to 1 on adapters without anisotropic filtering.
                anisotropy_clamp: 8,
                ..Default::default()
            })
        };
        Self {
            images: HashMap::new(),
            white: upload(device, queue, 1, 1, &[255; 4], false),
            repeat: sampler(AddressMode::Repeat),
            clamp: sampler(AddressMode::ClampToEdge),
        }
    }

    pub fn begin_frame(&mut self) {
        // Retain the previous working set. Detached images expire after an idle frame.
        self.images
            .retain(|_, entry| std::mem::take(&mut entry.used));
    }

    pub fn reload(&mut self, path: &Path) {
        for ((file, _), entry) in &mut self.images {
            if file == path {
                entry.stamp = (u64::MAX, SystemTime::UNIX_EPOCH);
            }
        }
    }

    pub fn get(
        &mut self,
        device: &Device,
        queue: &Queue,
        path: Option<&Path>,
        srgb: bool,
        warnings: &mut Vec<String>,
    ) -> Result<TextureView> {
        let Some(path) = path else {
            return Ok(self.white.clone());
        };
        let key = (path.to_owned(), srgb);
        let mut old = self.images.get_mut(&key);
        if let Some(entry) = &mut old {
            if entry.used {
                return Ok(entry.view.clone());
            }
            entry.used = true;
        }
        let mut load = || -> Result<Option<Entry>> {
            let before = stamp(path).map_err(failed)?;
            if old.as_ref().is_some_and(|e| e.stamp == before) {
                return Ok(None);
            }
            let bytes = fs::read(path).map_err(failed)?;
            if stamp(path).map_err(failed)? != before || bytes.len() as u64 != before.0 {
                return Err(failed("image changed while reading"));
            }
            let hash = ContentHash::from_bytes(&bytes);
            if let Some(e) = old.as_mut()
                && e.hash == hash
            {
                e.stamp = before;
                return Ok(None);
            }
            let mut reader = image::ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(failed)?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(device.limits().max_texture_dimension_2d);
            limits.max_image_height = limits.max_image_width;
            reader.limits(limits);
            let data = reader.decode().map_err(failed)?.into_rgba8();
            let view = upload(device, queue, data.width(), data.height(), &data, srgb);
            Ok(Some(Entry {
                stamp: before,
                hash,
                view,
                used: true,
            }))
        };
        match load() {
            Ok(Some(entry)) => {
                let view = entry.view.clone();
                self.images.insert(key, entry);
                Ok(view)
            }
            Ok(None) => Ok(old.unwrap().view.clone()),
            Err(e) => {
                if let Some(last) = old {
                    warnings.push(format!(
                        "{}: {e}, using last valid {}",
                        path.display(),
                        last.hash
                    ));
                    Ok(last.view.clone())
                } else {
                    Err(failed(format!("{}: {e}", path.display())))
                }
            }
        }
    }
}
