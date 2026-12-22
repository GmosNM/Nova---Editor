use super::*;
use crate::extensions::manifest::safe_relative_path;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 1024;
const MAX_DECODE_SIDE: u32 = 4096;
const MAX_REMOTE_IMAGES: usize = 256;

enum RemoteImage {
    Pending(Receiver<Result<Vec<u8>, String>>),
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Default)]
pub(super) struct MarketplaceMedia {
    local: HashMap<(PathBuf, u32), Option<egui::TextureHandle>>,
    remote: HashMap<String, RemoteImage>,
    failed_local: HashSet<(PathBuf, u32)>,
}

impl MarketplaceMedia {
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let urls: Vec<String> = self.remote.keys().cloned().collect();
        for url in urls {
            let Some(RemoteImage::Pending(receiver)) = self.remote.get(&url) else {
                continue;
            };
            match receiver.try_recv() {
                Ok(Ok(bytes)) => {
                    let texture =
                        decode_texture(ctx, &format!("nova-marketplace:{url}"), &bytes, 512);
                    self.remote.insert(
                        url.clone(),
                        texture.map_or(RemoteImage::Failed, RemoteImage::Ready),
                    );
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.remote.insert(url.clone(), RemoteImage::Failed);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    pub(super) fn has_pending(&self) -> bool {
        self.remote
            .values()
            .any(|state| matches!(state, RemoteImage::Pending(_)))
    }

    pub(super) fn local_texture(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        max_side: u32,
    ) -> Option<egui::TextureHandle> {
        let key = (path.to_path_buf(), max_side);
        if let Some(existing) = self.local.get(&key) {
            return existing.clone();
        }
        if self.failed_local.contains(&key) {
            return None;
        }
        let bytes = match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() && metadata.len() <= MAX_IMAGE_BYTES as u64 => {
                match fs::read(path) {
                    Ok(bytes) if bytes.len() <= MAX_IMAGE_BYTES => bytes,
                    _ => {
                        self.failed_local.insert(key.clone());
                        self.local.insert(key, None);
                        return None;
                    }
                }
            }
            _ => {
                self.failed_local.insert(key.clone());
                self.local.insert(key, None);
                return None;
            }
        };
        let texture = decode_texture(
            ctx,
            &format!("nova-marketplace-local:{}", path.display()),
            &bytes,
            max_side,
        );
        if texture.is_none() {
            self.failed_local.insert(key.clone());
        }
        self.local.insert(key, texture.clone());
        texture
    }

    pub(super) fn remote_texture(
        &mut self,
        ctx: &egui::Context,
        url: &str,
        catalog_url: &str,
    ) -> Option<egui::TextureHandle> {
        if self.remote.len() >= MAX_REMOTE_IMAGES {
            self.remote.clear();
        }
        if !self.remote.contains_key(url) {
            let fetch_url = url.to_string();
            let catalog_url = catalog_url.to_string();
            let (sender, receiver) = mpsc::channel();
            thread::spawn(move || {
                let result = crate::extensions::catalog::fetch_image(&fetch_url, &catalog_url);
                let _ = sender.send(result);
            });
            self.remote
                .insert(url.to_string(), RemoteImage::Pending(receiver));
        }
        match self.remote.get(url) {
            Some(RemoteImage::Ready(texture)) => Some(texture.clone()),
            Some(RemoteImage::Pending(_)) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                None
            }
            _ => None,
        }
    }
}

pub(super) fn package_asset_path(package_root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.trim();
    if relative.is_empty() || !safe_relative_path(relative) {
        return None;
    }
    let root = fs::canonicalize(package_root).ok()?;
    let candidate = fs::canonicalize(root.join(relative.replace('\\', "/"))).ok()?;
    if !candidate.starts_with(&root) || !candidate.is_file() {
        return None;
    }
    Some(candidate)
}

fn decode_texture(
    ctx: &egui::Context,
    key: &str,
    bytes: &[u8],
    max_side: u32,
) -> Option<egui::TextureHandle> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes, max_side)?
    } else if looks_like_svg(bytes) {
        rasterize_svg(bytes, max_side)?
    } else {
        return None;
    };
    Some(ctx.load_texture(key, image, egui::TextureOptions::LINEAR))
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head);
    text.to_ascii_lowercase().contains("<svg")
}

fn rasterize_svg(bytes: &[u8], max_side: u32) -> Option<egui::ColorImage> {
    let max_side = max_side.clamp(1, MAX_IMAGE_SIDE);
    let tree = resvg::usvg::Tree::from_data(
        bytes,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .ok()?;
    let size = tree.size();
    let width = size.width();
    let height = size.height();
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let scale = (max_side as f32 / width).min(max_side as f32 / height);
    let target_width = ((width * scale).ceil() as u32).clamp(1, MAX_IMAGE_SIDE);
    let target_height = ((height * scale).ceil() as u32).clamp(1, MAX_IMAGE_SIDE);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(target_width, target_height)?;
    let transform = resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, 0.0, 0.0);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied(
        [target_width as usize, target_height as usize],
        pixmap.data(),
    ))
}

fn decode_png(bytes: &[u8], max_side: u32) -> Option<egui::ColorImage> {
    let max_side = max_side.clamp(1, MAX_IMAGE_SIDE);
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    if reader.info().width == 0
        || reader.info().height == 0
        || reader.info().width > MAX_DECODE_SIDE
        || reader.info().height > MAX_DECODE_SIDE
    {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let width = info.width;
    let height = info.height;
    if width == 0 || height == 0 || width > MAX_DECODE_SIDE || height > MAX_DECODE_SIDE {
        return None;
    }
    buffer.truncate(info.buffer_size());
    let pixel_count = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            if buffer.len() != pixel_count.checked_mul(4)? {
                return None;
            }
            buffer
        }
        png::ColorType::Rgb => {
            if buffer.len() != pixel_count.checked_mul(3)? {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for pixel in buffer.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            if buffer.len() != pixel_count {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for &gray in &buffer {
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            if buffer.len() != pixel_count.checked_mul(2)? {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for pixel in buffer.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
            rgba
        }
        png::ColorType::Indexed => return None,
    };
    let (width, height, rgba) = if width > max_side || height > max_side {
        downscale_rgba(&rgba, width, height, max_side)?
    } else {
        (width, height, rgba)
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [usize::try_from(width).ok()?, usize::try_from(height).ok()?],
        &rgba,
    ))
}

fn downscale_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    max_side: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let max_side = max_side.clamp(1, MAX_IMAGE_SIDE);
    let source_width = usize::try_from(width).ok()?;
    let source_height = usize::try_from(height).ok()?;
    if source_width == 0
        || source_height == 0
        || rgba.len() != source_width.checked_mul(source_height)?.checked_mul(4)?
    {
        return None;
    }
    let scale = (max_side as f32 / width as f32).min(max_side as f32 / height as f32);
    let target_width = ((width as f32 * scale).ceil() as u32).clamp(1, max_side);
    let target_height = ((height as f32 * scale).ceil() as u32).clamp(1, max_side);
    let target_width_usize = target_width as usize;
    let target_height_usize = target_height as usize;
    let mut output = Vec::with_capacity(
        target_width_usize
            .checked_mul(target_height_usize)?
            .checked_mul(4)?,
    );
    for y in 0..target_height_usize {
        let source_y = (y * source_height) / target_height_usize;
        for x in 0..target_width_usize {
            let source_x = (x * source_width) / target_width_usize;
            let offset = (source_y * source_width + source_x) * 4;
            output.extend_from_slice(&rgba[offset..offset + 4]);
        }
    }
    Some((target_width, target_height, output))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_2x2() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
                ])
                .unwrap();
        }
        out
    }

    #[test]
    fn decodes_png_and_svg_marketplace_images() {
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |_ui| {})
            .drop_without_applying_deltas();
        let png = decode_texture(&ctx, "test-png", &png_2x2(), 64).expect("png decodes");
        assert_eq!(png.resolution(), [2, 2]);
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32" fill="#ff0000"/></svg>"##;
        let image = rasterize_svg(svg, 64).expect("svg rasterizes");
        assert_eq!(image.resolution(), [64, 32]);
        let svg_texture = decode_texture(&ctx, "test-svg", svg, 64).expect("svg decodes");
        assert_eq!(svg_texture.resolution(), [64, 32]);
        assert!(decode_texture(&ctx, "bad", b"not an image", 64).is_none());
        ctx.run_ui(Default::default(), |_ui| {})
            .drop_without_applying_deltas();
    }

    #[test]
    fn downscales_oversized_rgba_images() {
        let rgba = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160,
        ];
        let (width, height, scaled) = downscale_rgba(&rgba, 4, 2, 2).expect("downscale");
        assert_eq!((width, height), (2, 1));
        assert_eq!(
            scaled,
            vec![255, 0, 0, 255, 0, 0, 255, 255]
        );
    }

    #[test]
    fn package_asset_paths_are_confined() {
        let root = std::env::temp_dir().join(format!("nova-media-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("media")).unwrap();
        fs::write(root.join("media/icon.png"), png_2x2()).unwrap();
        assert!(package_asset_path(&root, "media/icon.png").is_some());
        assert!(package_asset_path(&root, "../outside.png").is_none());
        assert!(package_asset_path(&root, "media/missing.png").is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
